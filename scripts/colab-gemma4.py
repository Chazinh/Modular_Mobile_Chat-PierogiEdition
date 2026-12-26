# Provision and start Gemma 4 31B on a Google Colab L4 VM with a Cloudflare tunnel.
# NOTE: Do NOT add `from __future__` imports here because `colab exec --env` prepends
# `os.environ[...]` assignments at the top of the file before execution.

import json
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import tarfile
import time
import urllib.error
import urllib.request
import zipfile
from pathlib import Path

MODEL_HF = "llmfan46/gemma-4-31B-it-uncensored-heretic-GGUF:Q4_K_M"
MODEL_ALIAS = "gemma-4-31b"
PREFERRED_LLAMA_PORT = 8080
LLAMA_LOG = Path("/tmp/llama-server.log")
CLOUDFLARED_LOG = Path("/tmp/cloudflared.log")
LLAMA_CUDA_DIR = Path("/opt/llama-cpp-cuda")
BOOTSTRAP_STATE = Path("/tmp/colab-bootstrap-state.json")
BOOTSTRAP_LOG = Path("/tmp/colab-bootstrap.log")


def write_bootstrap_state(status: str, stage: str, error: str = "", port=None, vram=None):
    payload = {
        "status": status,
        "stage": stage,
        "error": error,
        "pid": os.getpid(),
        "port": port,
        "vram": vram,
        "updatedAt": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
    }
    state_path = BOOTSTRAP_STATE
    state_path.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = state_path.with_name(f"{state_path.name}.{os.getpid()}.tmp")
    tmp_path.write_text(json.dumps(payload), encoding="utf-8")
    tmp_path.replace(state_path)
    return payload


def pick_listen_port(preferred: int = PREFERRED_LLAMA_PORT) -> int:
    for port in [preferred, *range(preferred + 1, preferred + 20)]:
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
            try:
                sock.bind(("0.0.0.0", port))
                return port
            except OSError:
                continue
    raise RuntimeError(f"No free TCP port found in range {preferred}..{preferred + 19}")


def require_env(name: str) -> str:
    val = os.environ.get(name, "").strip()
    if not val:
        raise RuntimeError(f"Missing required environment variable: {name}")
    return val


def run_cmd(cmd, check=True, capture=True, env=None):
    return subprocess.run(
        cmd,
        check=check,
        text=True,
        capture_output=capture,
        env=env,
    )


def check_l4_gpu():
    res = run_cmd(
        [
            "nvidia-smi",
            "--query-gpu=name,memory.total,memory.used,memory.free",
            "--format=csv,noheader",
        ],
        check=False,
    )
    if res.returncode != 0:
        raise RuntimeError(f"nvidia-smi failed: {res.stderr.strip()}")
    gpu_info = res.stdout.strip()
    print(f"[gpu] {gpu_info}", flush=True)
    if "L4" not in gpu_info.upper():
        raise RuntimeError(f"Expected NVIDIA L4 GPU, found: {gpu_info}")
    return gpu_info


def query_gpu_vram():
    res = run_cmd(
        [
            "nvidia-smi",
            "--query-gpu=name,memory.used,memory.total,utilization.gpu",
            "--format=csv,noheader,nounits",
        ],
        check=False,
    )
    if res.returncode != 0:
        return None
    line = res.stdout.strip().splitlines()[0]
    parts = [p.strip() for p in line.split(",")]
    if len(parts) >= 4:
        return {
            "name": parts[0],
            "used_mib": int(float(parts[1])),
            "total_mib": int(float(parts[2])),
            "util_pct": int(float(parts[3])),
        }
    return None


def find_llama_binaries():
    search_dirs = []
    for entry in os.environ.get("PATH", "").split(os.pathsep):
        if entry:
            search_dirs.append(Path(entry))
    search_dirs.extend(
        [
            LLAMA_CUDA_DIR,
            LLAMA_CUDA_DIR / "bin",
            LLAMA_CUDA_DIR / "build" / "bin",
            Path.home() / ".local" / "bin",
            Path("/root/.local/bin"),
            Path("/usr/local/bin"),
            Path("/usr/bin"),
        ]
    )
    found = {}
    for d in search_dirs:
        if not d.exists():
            continue
        for name in ("llama", "llama-server"):
            candidate = d / name
            if candidate.is_file() and os.access(candidate, os.X_OK) and name not in found:
                found[name] = str(candidate)
    return found


def has_cuda_support(binary_path: str) -> bool:
    bin_dir = Path(binary_path).resolve().parent
    # Check adjacent shared libraries for CUDA backend
    for so_pat in ("*ggml-cuda*.so*", "*cudart*.so*", "*cublas*.so*"):
        if list(bin_dir.glob(so_pat)):
            return True

    # Check ldd output
    ldd_res = run_cmd(["ldd", binary_path], check=False)
    if ldd_res.returncode == 0 and any(
        tok in ldd_res.stdout.lower() for tok in ("libcuda", "libcudart", "libcublas", "ggml-cuda")
    ):
        return True

    # Check --list-devices or --version output
    for flag in ("--list-devices", "--version"):
        cmd = [binary_path, "serve", flag] if Path(binary_path).name == "llama" else [binary_path, flag]
        res = run_cmd(cmd, check=False)
        combined = (res.stdout + "\n" + res.stderr).lower()
        if "cuda" in combined and "no cuda" not in combined:
            return True

    return False


def install_llama_from_release_cuda():
    print("[llama] Falling back to official ggml-org/llama.cpp Linux CUDA release...", flush=True)
    req = urllib.request.Request(
        "https://api.github.com/repos/ggml-org/llama.cpp/releases/latest",
        headers={"User-Agent": "modularchat-colab-gemma4"},
    )
    with urllib.request.urlopen(req, timeout=30) as resp:
        release = json.loads(resp.read().decode("utf-8"))

    assets = release.get("assets", [])
    cuda_asset = None
    for preferred in (
        lambda n: "ubuntu" in n and "cuda" in n and (n.endswith(".tar.gz") or n.endswith(".tgz") or n.endswith(".zip")),
        lambda n: "linux" in n and "cuda" in n and (n.endswith(".tar.gz") or n.endswith(".tgz") or n.endswith(".zip")),
        lambda n: "bin-ubuntu-x64" in n and (n.endswith(".tar.gz") or n.endswith(".tgz") or n.endswith(".zip")),
    ):
        for a in assets:
            name_l = a.get("name", "").lower()
            if preferred(name_l):
                cuda_asset = a
                break
        if cuda_asset:
            break

    if not cuda_asset:
        raise RuntimeError(
            "No Linux CUDA release asset found in ggml-org/llama.cpp latest release"
        )

    url = cuda_asset["browser_download_url"]
    archive_path = Path("/tmp") / cuda_asset["name"]
    print(f"[llama] Downloading {cuda_asset['name']}...", flush=True)
    urllib.request.urlretrieve(url, archive_path)

    if LLAMA_CUDA_DIR.exists():
        shutil.rmtree(LLAMA_CUDA_DIR)
    LLAMA_CUDA_DIR.mkdir(parents=True, exist_ok=True)

    if archive_path.name.endswith(".zip"):
        with zipfile.ZipFile(archive_path, "r") as zf:
            zf.extractall(LLAMA_CUDA_DIR)
    else:
        with tarfile.open(archive_path, "r:gz") as tf:
            tf.extractall(LLAMA_CUDA_DIR)

    # Locate extracted llama-server
    for p in LLAMA_CUDA_DIR.rglob("llama-server"):
        if p.is_file():
            os.chmod(p, 0o755)
            # Ensure shared libs next to it are discoverable
            if p.parent != LLAMA_CUDA_DIR:
                for item in p.parent.iterdir():
                    target = LLAMA_CUDA_DIR / item.name
                    if not target.exists():
                        shutil.move(str(item), str(target))
            break


def ensure_llama_cpp():
    bins = find_llama_binaries()
    for candidate in (bins.get("llama"), bins.get("llama-server")):
        if candidate and has_cuda_support(candidate):
            print(f"[llama] Using existing CUDA binary: {candidate}", flush=True)
            return candidate

    print("[llama] Installing via https://llama.app/install.sh ...", flush=True)
    run_cmd(["bash", "-lc", "curl -LsSf https://llama.app/install.sh | sh"], check=False)

    bins = find_llama_binaries()
    for candidate in (bins.get("llama"), bins.get("llama-server")):
        if candidate and has_cuda_support(candidate):
            print(f"[llama] Installed CUDA-capable binary: {candidate}", flush=True)
            return candidate

    install_llama_from_release_cuda()
    bins = find_llama_binaries()
    for candidate in (bins.get("llama"), bins.get("llama-server")):
        if candidate and has_cuda_support(candidate):
            print(f"[llama] Installed fallback CUDA binary: {candidate}", flush=True)
            return candidate

    raise RuntimeError(
        f"Could not find a CUDA-capable llama/llama-server binary. Found: {bins}"
    )


def ensure_cloudflared():
    cf = shutil.which("cloudflared")
    if cf:
        print(f"[cloudflared] Using existing binary: {cf}", flush=True)
        return cf

    deb_path = Path("/tmp/cloudflared-linux-amd64.deb")
    print("[cloudflared] Installing cloudflared deb...", flush=True)
    urllib.request.urlretrieve(
        "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-amd64.deb",
        deb_path,
    )
    run_cmd(["dpkg", "-i", str(deb_path)], check=True)
    cf = shutil.which("cloudflared")
    if not cf:
        raise RuntimeError("cloudflared installation succeeded but binary not found in PATH")
    return cf


def _has_flag(help_text: str, flag: str) -> bool:
    return re.search(rf"(?<!\S){re.escape(flag)}(?![-\w])", help_text) is not None


def build_llama_command(binary_path: str, api_key: str, port: int):
    bins = find_llama_binaries()
    use_serve_subcommand = False
    if Path(binary_path).name == "llama":
        help_check = run_cmd([binary_path, "serve", "--help"], check=False)
        if help_check.returncode == 0:
            use_serve_subcommand = True
            help_text = help_check.stdout + "\n" + help_check.stderr
        elif "llama-server" in bins:
            binary_path = bins["llama-server"]
            help_check = run_cmd([binary_path, "--help"], check=False)
            help_text = help_check.stdout + "\n" + help_check.stderr
        else:
            help_text = ""
    else:
        help_check = run_cmd([binary_path, "--help"], check=False)
        help_text = help_check.stdout + "\n" + help_check.stderr

    cmd = [binary_path]
    if use_serve_subcommand:
        cmd.append("serve")

    cmd.extend(
        [
            "-hf",
            MODEL_HF,
            "--host",
            "0.0.0.0",
            "--port",
            str(port),
            "--api-key",
            api_key,
            "-ngl",
            "99",
            "-c",
            "16384",
            "-fa",
            "on",
            "-ctk",
            "q8_0",
            "-ctv",
            "q8_0",
            "--temp",
            "1.0",
            "--top-p",
            "0.95",
            "--top-k",
            "64",
            "--reasoning",
            "off",
        ]
    )
    if _has_flag(help_text, "--no-mmproj"):
        cmd.append("--no-mmproj")
    elif _has_flag(help_text, "--no-mmproj-auto"):
        cmd.append("--no-mmproj-auto")
    elif _has_flag(help_text, "--no-mmproj-offload"):
        cmd.append("--no-mmproj-offload")

    if _has_flag(help_text, "--parallel"):
        cmd.extend(["--parallel", "1"])
    elif _has_flag(help_text, "-np"):
        cmd.extend(["-np", "1"])

    if _has_flag(help_text, "--cache-reuse"):
        cmd.extend(["--cache-reuse", "256"])

    if _has_flag(help_text, "--batch-size"):
        cmd.extend(["--batch-size", "2048"])
    elif _has_flag(help_text, "-b"):
        cmd.extend(["-b", "2048"])

    if _has_flag(help_text, "--ubatch-size"):
        cmd.extend(["--ubatch-size", "512"])
    elif _has_flag(help_text, "-ub"):
        cmd.extend(["-ub", "512"])

    if _has_flag(help_text, "--alias"):
        cmd.extend(["--alias", MODEL_ALIAS])

    return cmd


def stop_existing_services(stop_llama: bool = True, stop_cloudflared: bool = True):
    patterns = []
    if stop_llama:
        patterns.extend(["llama-server", "llama serve"])
    if stop_cloudflared:
        patterns.append("cloudflared")
    for pattern in patterns:
        run_cmd(["pkill", "-f", pattern], check=False)
    if patterns:
        time.sleep(1.0)


def tail_file(path: Path, lines: int = 30) -> str:
    if not path.exists():
        return ""
    content = path.read_text(encoding="utf-8", errors="replace").splitlines()
    return "\n".join(content[-lines:])


def http_get_status(url: str, timeout: float = 5.0, headers=None):
    merged_headers = {"User-Agent": "modularchat-colab-gemma4"}
    if headers:
        merged_headers.update(headers)
    req = urllib.request.Request(url, method="GET", headers=merged_headers)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return resp.status, resp.read().decode("utf-8", errors="replace")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", errors="replace")
    except Exception as e:
        return 0, str(e)


def find_running_llama_port(api_key: str):
    for port in range(PREFERRED_LLAMA_PORT, PREFERRED_LLAMA_PORT + 20):
        status, _ = http_get_status(f"http://127.0.0.1:{port}/health", timeout=2.0)
        if status != 200:
            continue
        m_status, _ = http_get_status(
            f"http://127.0.0.1:{port}/v1/models",
            timeout=3.0,
            headers={"Authorization": f"Bearer {api_key}"},
        )
        if m_status != 200:
            continue
        vram = query_gpu_vram()
        if vram and vram.get("used_mib", 0) >= 2000:
            return port, vram
    return None


def start_llama_server(binary_path: str, api_key: str, port: int):
    cmd = build_llama_command(binary_path, api_key, port)
    env = os.environ.copy()
    bin_dir = str(Path(binary_path).resolve().parent)
    existing_ld = env.get("LD_LIBRARY_PATH", "")
    env["LD_LIBRARY_PATH"] = f"{bin_dir}:{existing_ld}" if existing_ld else bin_dir

    if LLAMA_LOG.exists():
        LLAMA_LOG.unlink()

    print(
        f"[llama] Starting server on 0.0.0.0:{port} for {MODEL_HF}...",
        flush=True,
    )
    log_file = open(LLAMA_LOG, "w", encoding="utf-8")
    proc = subprocess.Popen(
        cmd,
        stdin=subprocess.DEVNULL,
        stdout=log_file,
        stderr=subprocess.STDOUT,
        start_new_session=True,
        env=env,
    )
    log_file.close()

    deadline = time.time() + 1800
    last_report = 0.0
    while time.time() < deadline:
        rc = proc.poll()
        if rc is not None:
            raise RuntimeError(
                f"llama server exited early with code {rc}.\nLog tail:\n{tail_file(LLAMA_LOG, 40)}"
            )
        status, _ = http_get_status(f"http://127.0.0.1:{port}/health", timeout=3.0)
        if status == 200:
            vram = query_gpu_vram()
            print(f"[llama] Ready (HTTP 200). GPU status: {vram}", flush=True)
            if not vram or vram["used_mib"] < 2000:
                raise RuntimeError(
                    f"llama server became healthy but GPU VRAM usage is unexpectedly low ({vram}). "
                    f"Check CUDA offload.\nLog tail:\n{tail_file(LLAMA_LOG, 30)}"
                )
            write_bootstrap_state("running", "model_ready", port=port, vram=vram)
            return proc, vram
        now = time.time()
        if now - last_report >= 15.0:
            last_report = now
            vram = query_gpu_vram()
            write_bootstrap_state("running", "loading_model", port=port, vram=vram)
            print(
                f"[llama] Waiting for model load/health (status={status}, vram={vram})...",
                flush=True,
            )
        time.sleep(3.0)

    raise RuntimeError(f"Timed out waiting for llama server health.\nLog tail:\n{tail_file(LLAMA_LOG, 40)}")


def build_cloudflared_command(cf_bin: str, tunnel_token: str, port: int):
    help_chunks = []
    for sub in (["tunnel", "--help"], ["tunnel", "run", "--help"]):
        res = run_cmd([cf_bin, *sub], check=False)
        help_chunks.append((res.stdout or "") + "\n" + (res.stderr or ""))
    help_text = "\n".join(help_chunks)
    protocol_args = ["--protocol", "http2"] if _has_flag(help_text, "--protocol") else []
    if tunnel_token:
        return [
            cf_bin,
            "tunnel",
            "--no-autoupdate",
            *protocol_args,
            "--logfile",
            str(CLOUDFLARED_LOG),
            "run",
            "--token",
            tunnel_token,
        ]
    return [
        cf_bin,
        "tunnel",
        "--no-autoupdate",
        *protocol_args,
        "--url",
        f"http://127.0.0.1:{port}",
        "--logfile",
        str(CLOUDFLARED_LOG),
    ]


def cloudflared_env():
    env = os.environ.copy()
    # Force HTTP/2 even if a newer cloudflared hides --protocol from --help (avoids QUIC/UDP drops on Colab).
    env["TUNNEL_TRANSPORT_PROTOCOL"] = "http2"
    return env


def clear_upstream(gateway_url: str, admin_token: str):
    if not gateway_url or not admin_token:
        return
    endpoint = f"{gateway_url.rstrip('/')}/_admin/upstream"
    req = urllib.request.Request(
        endpoint,
        method="DELETE",
        headers={
            "X-Admin-Token": admin_token,
            "User-Agent": "modularchat-colab-gemma4",
        },
    )
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            resp.read()
    except Exception:
        pass


def start_cloudflared(cf_bin: str, tunnel_token: str, port: int, gateway_url: str = "", admin_token: str = ""):
    if CLOUDFLARED_LOG.exists():
        CLOUDFLARED_LOG.unlink()

    if tunnel_token:
        print("[cloudflared] Starting Zero Trust named tunnel...", flush=True)
        cmd = build_cloudflared_command(cf_bin, tunnel_token, port)
        log_file = open(CLOUDFLARED_LOG, "w", encoding="utf-8")
        proc = subprocess.Popen(
            cmd,
            stdin=subprocess.DEVNULL,
            stdout=log_file,
            stderr=subprocess.STDOUT,
            start_new_session=True,
            env=cloudflared_env(),
        )
        log_file.close()
        time.sleep(5.0)
        if proc.poll() is not None:
            raise RuntimeError(f"cloudflared exited early.\n{tail_file(CLOUDFLARED_LOG, 30)}")
        return proc, None

    tunnel_re = re.compile(r"https://[a-z0-9-]+\.trycloudflare\.com", re.IGNORECASE)
    last_error = ""
    for attempt in range(1, 3):
        if CLOUDFLARED_LOG.exists():
            CLOUDFLARED_LOG.unlink()
        print(f"[cloudflared] Starting quick tunnel for http://127.0.0.1:{port} (attempt {attempt}/2)...", flush=True)
        cmd = build_cloudflared_command(cf_bin, "", port)
        log_file = open(CLOUDFLARED_LOG, "w", encoding="utf-8")
        proc = subprocess.Popen(
            cmd,
            stdin=subprocess.DEVNULL,
            stdout=log_file,
            stderr=subprocess.STDOUT,
            start_new_session=True,
            env=cloudflared_env(),
        )
        log_file.close()

        tunnel_url = None
        registered = False
        deadline = time.time() + 60.0
        while time.time() < deadline:
            if proc.poll() is not None:
                last_error = f"cloudflared exited early with code {proc.returncode}.\n{tail_file(CLOUDFLARED_LOG, 30)}"
                break
            if CLOUDFLARED_LOG.exists():
                text = CLOUDFLARED_LOG.read_text(encoding="utf-8", errors="replace")
                if not tunnel_url:
                    m = tunnel_re.search(text)
                    if m:
                        tunnel_url = m.group(0)
                if tunnel_url and "registered tunnel connection" in text.lower():
                    registered = True
                    break
            time.sleep(1.0)

        if not tunnel_url or not registered:
            last_error = last_error or f"Timed out waiting for tunnel registration.\n{tail_file(CLOUDFLARED_LOG, 30)}"
            try:
                proc.terminate()
                proc.wait(timeout=5)
            except Exception:
                pass
            continue

        print(f"[cloudflared] Tunnel URL acquired and registered: {tunnel_url}", flush=True)
        time.sleep(3.0)

        if gateway_url and admin_token:
            register_upstream(gateway_url, admin_token, tunnel_url)
            health_url = f"{gateway_url.rstrip('/')}/health"
            health_deadline = time.time() + 75.0
            last_status = 0
            last_body = ""
            while time.time() < health_deadline:
                status, body = http_get_status(health_url, timeout=8.0)
                last_status, last_body = status, body
                if status == 200:
                    try:
                        if json.loads(body).get("ok") is True:
                            print("[cloudflared] Verified gateway /health -> 200 ok", flush=True)
                            return proc, tunnel_url
                    except Exception:
                        pass
                time.sleep(3.0)
            last_error = f"Gateway {health_url} did not become healthy (last status={last_status}, body={last_body})"
        else:
            health_deadline = time.time() + 45.0
            last_status = 0
            while time.time() < health_deadline:
                status, _ = http_get_status(f"{tunnel_url}/health", timeout=6.0)
                last_status = status
                if status == 200:
                    print("[cloudflared] Verified tunnel /health -> 200", flush=True)
                    return proc, tunnel_url
                time.sleep(2.0)
            last_error = f"Tunnel {tunnel_url}/health did not return 200 (last status={last_status}).\n{tail_file(CLOUDFLARED_LOG, 30)}"

        try:
            proc.terminate()
            proc.wait(timeout=5)
        except Exception:
            pass

    raise RuntimeError(last_error or "cloudflared quick tunnel failed")


def register_upstream(gateway_url: str, admin_token: str, tunnel_url: str):
    endpoint = f"{gateway_url.rstrip('/')}/_admin/upstream"
    payload = json.dumps({"upstream": tunnel_url}).encode("utf-8")
    req = urllib.request.Request(
        endpoint,
        data=payload,
        method="POST",
        headers={
            "Content-Type": "application/json",
            "X-Admin-Token": admin_token,
            "User-Agent": "modularchat-colab-gemma4",
        },
    )
    try:
        with urllib.request.urlopen(req, timeout=15) as resp:
            body = resp.read().decode("utf-8", errors="replace")
            if resp.status != 200:
                raise RuntimeError(f"Failed registering upstream ({resp.status}): {body}")
            data = json.loads(body)
            if not data.get("ok"):
                raise RuntimeError(f"Gateway rejected upstream registration: {body}")
            print(f"[gateway] Registered upstream at {endpoint} (updatedAt={data.get('updatedAt')})", flush=True)
    except urllib.error.HTTPError as exc:
        err_body = exc.read().decode("utf-8", errors="replace")
        raise RuntimeError(f"Failed registering upstream ({exc.code}): {err_body}") from exc


def stop_previous_supervisor():
    if not BOOTSTRAP_STATE.exists():
        return
    try:
        cur = json.loads(BOOTSTRAP_STATE.read_text(encoding="utf-8"))
        old_pid = cur.get("pid")
        if isinstance(old_pid, int) and old_pid > 0 and old_pid != os.getpid():
            os.kill(old_pid, signal.SIGTERM)
            time.sleep(0.5)
    except Exception:
        pass


def run_supervisor(
    llama_bin,
    cf_bin: str,
    api_key: str,
    tunnel_token: str,
    listen_port: int,
    gateway_url: str,
    admin_token: str,
    cf_proc,
    interval: float = 20.0,
    max_cycles: int = 0,
):
    health_url = f"{gateway_url.rstrip('/')}/health"
    llama_failures = 0
    gateway_failures = 0
    cycles = 0
    while max_cycles <= 0 or cycles < max_cycles:
        time.sleep(interval)
        cycles += 1
        try:
            l_status, _ = http_get_status(f"http://127.0.0.1:{listen_port}/health", timeout=5.0)
            if l_status == 200:
                llama_failures = 0
            else:
                llama_failures += 1
                if llama_failures >= 3:
                    print(f"[watchdog] llama-server unhealthy (status={l_status}); restarting...", flush=True)
                    stop_existing_services(stop_llama=True, stop_cloudflared=False)
                    if not llama_bin:
                        llama_bin = ensure_llama_cpp()
                    _, vram = start_llama_server(llama_bin, api_key, listen_port)
                    write_bootstrap_state("ready", "online", port=listen_port, vram=vram)
                    llama_failures = 0
                    gateway_failures = 0
                    continue

            cf_rc = cf_proc.poll() if cf_proc is not None else 1
            gw_ok = False
            gw_status = 0
            if cf_rc is None:
                gw_status, gw_body = http_get_status(health_url, timeout=8.0)
                if gw_status == 200:
                    try:
                        gw_ok = json.loads(gw_body).get("ok") is True
                    except Exception:
                        gw_ok = False

            if cf_rc is None and gw_ok:
                gateway_failures = 0
                continue

            gateway_failures = 2 if cf_rc is not None else (gateway_failures + 1)
            if gateway_failures >= 2:
                print(
                    f"[watchdog] Tunnel/gateway unhealthy (cf_rc={cf_rc}, gw_status={gw_status}); restarting cloudflared...",
                    flush=True,
                )
                stop_existing_services(stop_llama=False, stop_cloudflared=True)
                cf_proc, _ = start_cloudflared(
                    cf_bin,
                    tunnel_token,
                    listen_port,
                    gateway_url=gateway_url,
                    admin_token=admin_token,
                )
                write_bootstrap_state("ready", "online", port=listen_port, vram=query_gpu_vram())
                gateway_failures = 0
        except Exception as exc:
            print(f"[watchdog] recovery check error: {exc}", flush=True)
    return cf_proc


def main():
    stop_previous_supervisor()
    write_bootstrap_state("running", "gpu_check")
    api_key = require_env("LLM_API_KEY")
    gateway_url = require_env("FIXED_GATEWAY_URL")
    admin_token = require_env("CLOUDFLARE_ADMIN_TOKEN")
    tunnel_token = os.environ.get("CLOUDFLARE_TUNNEL_TOKEN", "").strip()

    check_l4_gpu()
    write_bootstrap_state("running", "install_cloudflared")
    cf_bin = ensure_cloudflared()
    llama_bin = None
    existing = find_running_llama_port(api_key)
    if existing:
        listen_port, vram = existing
        print(f"[llama] Reusing healthy CUDA server on port {listen_port} (vram={vram}).", flush=True)
        stop_existing_services(stop_llama=False, stop_cloudflared=True)
        write_bootstrap_state("running", "model_ready", port=listen_port, vram=vram)
    else:
        clear_upstream(gateway_url, admin_token)
        write_bootstrap_state("running", "install_llama")
        llama_bin = ensure_llama_cpp()
        stop_existing_services(stop_llama=True, stop_cloudflared=True)
        listen_port = pick_listen_port(PREFERRED_LLAMA_PORT)
        if listen_port != PREFERRED_LLAMA_PORT:
            print(f"[llama] Port {PREFERRED_LLAMA_PORT} is in use; using port {listen_port}.", flush=True)
        write_bootstrap_state("running", "loading_model", port=listen_port)
        _, vram = start_llama_server(llama_bin, api_key, listen_port)
    write_bootstrap_state("running", "starting_tunnel", port=listen_port, vram=vram)
    cf_proc, _ = start_cloudflared(cf_bin, tunnel_token, listen_port, gateway_url=gateway_url, admin_token=admin_token)
    write_bootstrap_state("ready", "online", port=listen_port, vram=vram)
    print("[done] Gemma 4 31B Colab L4 server and Cloudflare tunnel are online.", flush=True)
    if os.environ.get("COLAB_NO_WATCHDOG") != "1":
        interval = float(os.environ.get("COLAB_WATCHDOG_INTERVAL", "20") or "20")
        run_supervisor(
            llama_bin,
            cf_bin,
            api_key,
            tunnel_token,
            listen_port,
            gateway_url,
            admin_token,
            cf_proc,
            interval=max(5.0, interval),
        )


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        try:
            write_bootstrap_state("error", "failed", error=str(exc))
        except Exception:
            pass
        print(f"[error] {exc}", file=sys.stderr, flush=True)
        sys.exit(1)
