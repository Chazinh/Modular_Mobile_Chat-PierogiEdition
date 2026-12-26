import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';

const execFileAsync = promisify(execFile);
const __dirname = path.dirname(fileURLToPath(import.meta.url));
const projectRoot = path.resolve(__dirname, '..');
const ps1Path = path.join(projectRoot, 'scripts', 'start-colab-gemma4.ps1');
const pyPath = path.join(projectRoot, 'scripts', 'colab-gemma4.py');

function createFakeColabFixture(tmpDir, mode) {
  const stateFile = path.join(tmpDir, 'fake-state.json');
  fs.writeFileSync(stateFile, JSON.stringify({
    logoutCalls: 0,
    whoamiCalls: 0,
    usageCalls: 0,
    sessionsCalls: 0,
    newCalls: 0,
    uploadCalls: 0,
    launchCalls: 0,
    pollCalls: 0,
    keepAliveCalls: 0,
    callOrder: [],
    sawRequestTimeout: false,
  }));

  const shimJs = path.join(tmpDir, 'fake-colab.mjs');
  fs.writeFileSync(shimJs, `
import fs from 'node:fs';

const statePath = ${JSON.stringify(stateFile)};
const mode = ${JSON.stringify(mode)};
const args = process.argv.slice(2);
const cmd = args[0];
const state = JSON.parse(fs.readFileSync(statePath, 'utf8'));

function save() {
  fs.writeFileSync(statePath, JSON.stringify(state));
}

state.callOrder.push(cmd);

if (cmd === 'logout') {
  state.logoutCalls += 1;
  save();
  if (mode === 'logout_fail') {
    console.error('[colab] Failed to clear OAuth token.');
    process.exit(1);
  }
  console.log('[colab] Logged out.');
  process.exit(0);
}

if (cmd === 'whoami') {
  state.whoamiCalls += 1;
  save();
  if (mode === 'whoami_fail') {
    console.error('To authorize colab-cli, visit this URL in any browser:');
    console.error('[colab] whoami: authentication cancelled');
    process.exit(1);
  }
  if (mode === 'switch_account' || mode === 'whoami_oauth_stderr') {
    console.error('To authorize colab-cli, visit this URL in any browser:');
    console.error('  https://accounts.google.com/o/oauth2/auth?prompt=consent');
  }
  console.log('Auth provider: oauth2');
  console.log('Email:         nova-conta@example.com');
  process.exit(0);
}

if (cmd === 'usage') {
  state.usageCalls += 1;
  save();
  console.log('Current balance: 100.00 compute units');
  process.exit(0);
}

if (cmd === 'sessions') {
  state.sessionsCalls += 1;
  save();
  if ((mode === 'hang_new' || mode === 'assign_503') && state.newCalls < 2) {
    console.log('[colab] No active sessions found on server.');
    process.exit(0);
  }
  console.log('[gemma4-l4] gpu-l4-s-fake | Hardware: L4 | Shape: Standard | Variant: GPU');
  process.exit(0);
}

if (cmd === 'new') {
  state.newCalls += 1;
  if (Number(process.env.COLAB_CLI_REQUEST_TIMEOUT) > 0) {
    state.sawRequestTimeout = true;
  }
  save();
  if (mode === 'hang_new' && state.newCalls === 1) {
    console.log("[colab] Creating session 'gemma4-l4'...");
    await new Promise((resolve) => setTimeout(resolve, 30000));
    process.exit(0);
  }
  if (mode === 'assign_503' && state.newCalls === 1) {
    console.error('+-----------------------------------------------+');
    console.error('| C:\\\\tools\\\\.venv\\\\Lib\\\\site-packages\\\\colab_cli\\\\client.py:238 in _issue_request |');
    console.error('|   238   raise ColabRequestError(...)          |');
    console.error('+-----------------------------------------------+');
    console.error('ColabRequestError: Failed to issue request POST https://colab.research.google.com/tun/m/assign?nbh=abc&variant=GPU&accelerator=L4: Service Unavailable');
    process.exit(1);
  }
  console.log("[colab] Creating session 'gemma4-l4'...");
  console.log('[colab] Session READY.');
  process.exit(0);
}

if (cmd === 'upload') {
  state.uploadCalls += 1;
  save();
  if (mode === 'reconnect' && state.uploadCalls === 1) {
    console.error('RuntimeError: Proxy warmup not ready');
    process.exit(1);
  }
  console.log('Uploaded colab-gemma4.py');
  process.exit(0);
}

if (cmd === 'exec') {
  const fIdx = args.indexOf('-f');
  const scriptFile = fIdx >= 0 ? args[fIdx + 1] : '';
  if (scriptFile.endsWith('-launch.py')) {
    state.launchCalls += 1;
    save();
    if (mode === 'reconnect' && state.launchCalls <= 2) {
      console.error('RuntimeError: Connection was lost.');
      process.exit(1);
    }
    console.log('[bootstrap] Started PID 4242');
    process.exit(0);
  }
  if (scriptFile.includes('mc-colab-ka-')) {
    state.keepAliveCalls += 1;
    save();
    console.log('__MC_KEEPALIVE_OK__');
    process.exit(0);
  }
  if (scriptFile.endsWith('-poll.py')) {
    state.pollCalls += 1;
    save();
    if (mode === 'error') {
      console.log('__MC_POLL_JSON__:' + JSON.stringify({
        offset: 32,
        chunk: '[error] CUDA OOM fixture\\n',
        status: 'error',
        stage: 'loading_model',
        error: 'CUDA OOM fixture',
        alive: false,
      }));
      process.exit(0);
    }
    if (mode === 'ws_dead_gateway_ready') {
      console.error('RuntimeError: Connection was lost.');
      process.exit(1);
    }
    if (state.pollCalls === 1) {
      console.log('__MC_POLL_JSON__:' + JSON.stringify({
        offset: 40,
        chunk: '[gpu] NVIDIA L4, 0 MiB, 23034 MiB\\n',
        status: 'running',
        stage: 'loading_model',
        error: '',
        alive: true,
      }));
      process.exit(0);
    }
    if (state.pollCalls === 2) {
      if (mode === 'hang_poll') {
        await new Promise((resolve) => setTimeout(resolve, 30000));
        process.exit(0);
      }
      console.error('RuntimeError: Connection was lost.');
      process.exit(1);
    }
    console.log('__MC_POLL_JSON__:' + JSON.stringify({
      offset: 95,
      chunk: '[done] Gemma 4 31B Colab L4 server and Cloudflare tunnel are online.\\n',
      status: 'ready',
      stage: 'online',
      error: '',
      alive: false,
    }));
    process.exit(0);
  }
}

console.error('Unexpected args:', args);
process.exit(2);
`);

  const shimCmd = path.join(tmpDir, 'colab.cmd');
  fs.writeFileSync(shimCmd, `@echo off\r\n"${process.execPath}" "${shimJs}" %*\r\n`);
  return { shimCmd, stateFile };
}

async function startMockGateway(apiKey, options = {}) {
  let healthy = options.initiallyHealthy !== false;
  let healthRequests = 0;
  const server = http.createServer((req, res) => {
    if (req.url === '/health') {
      healthRequests += 1;
      if (options.healthyAfterHealthChecks && healthRequests >= options.healthyAfterHealthChecks) {
        healthy = true;
      }
      if (!healthy) {
        res.writeHead(503, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: false, error: 'upstream offline' }));
        return;
      }
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ ok: true, status: 'ok' }));
      return;
    }
    if (req.url === '/v1/models') {
      if (req.headers.authorization !== `Bearer ${apiKey}`) {
        res.writeHead(401, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ error: 'unauthorized' }));
        return;
      }
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ data: [{ id: 'gemma-4-31b' }] }));
      return;
    }
    res.writeHead(404);
    res.end();
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const addr = server.address();
  return {
    url: `http://127.0.0.1:${addr.port}`,
    close: () => new Promise((resolve) => server.close(resolve)),
  };
}

test('Regressao: start-colab-gemma4.ps1 recupera de Connection was lost no upload, launch e polling sem vazar segredos', { skip: process.platform !== 'win32' }, async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'mc-colab-reconnect-'));
  const apiKey = 'TEST_API_KEY_SECRET_NEVER_PRINT_12345';
  const adminToken = 'TEST_ADMIN_TOKEN_SECRET_NEVER_PRINT_67890';
  const gw = await startMockGateway(apiKey);
  try {
    const secretsFile = path.join(tmpDir, 'secrets.json');
    fs.writeFileSync(secretsFile, JSON.stringify({
      gatewayUrl: gw.url,
      apiKey,
      adminToken,
    }));
    const { shimCmd, stateFile } = createFakeColabFixture(tmpDir, 'reconnect');
    const res = await execFileAsync(
      process.env.MC_POWERSHELL_EXE || 'powershell.exe',
      [
        '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
        '-File', ps1Path,
        '-SecretsFile', secretsFile,
        '-ColabExe', shimCmd,
        '-PollIntervalSeconds', '1',
        '-MaxStartupSeconds', '60',
      ],
      { windowsHide: true, timeout: 60000 }
    );
    const out = res.stdout + '\n' + res.stderr;
    assert.match(out, /Conexao WebSocket oscilou;.*reconectando/);
    assert.match(out, /NVIDIA L4, 0 MiB, 23034 MiB/);
    assert.match(out, /\/health OK/);
    assert.match(out, /\/v1\/models OK: gemma-4-31b/);
    assert.ok(!out.includes(apiKey), 'apiKey nunca pode vazar no log');
    assert.ok(!out.includes(adminToken), 'adminToken nunca pode vazar no log');

    const counts = JSON.parse(fs.readFileSync(stateFile, 'utf8'));
    assert.equal(counts.uploadCalls, 2);
    assert.equal(counts.launchCalls, 3);
    assert.equal(counts.pollCalls, 3);
  } finally {
    await gw.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Regressao: start-colab-gemma4.ps1 propaga erro remoto do bootstrap imediatamente', { skip: process.platform !== 'win32' }, async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'mc-colab-err-'));
  const apiKey = 'TEST_API_KEY_SECRET_ERR_12345';
  const adminToken = 'TEST_ADMIN_TOKEN_SECRET_ERR_67890';
  try {
    const secretsFile = path.join(tmpDir, 'secrets.json');
    fs.writeFileSync(secretsFile, JSON.stringify({
      gatewayUrl: 'http://127.0.0.1:1',
      apiKey,
      adminToken,
    }));
    const { shimCmd } = createFakeColabFixture(tmpDir, 'error');
    await assert.rejects(
      () => execFileAsync(
        process.env.MC_POWERSHELL_EXE || 'powershell.exe',
        [
          '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
          '-File', ps1Path,
          '-SecretsFile', secretsFile,
          '-ColabExe', shimCmd,
          '-PollIntervalSeconds', '1',
          '-MaxStartupSeconds', '30',
        ],
        { windowsHide: true, timeout: 30000 }
      ),
      (err) => {
        const combined = String(err.stdout || '') + '\n' + String(err.stderr || '') + '\n' + err.message;
        assert.match(combined, /CUDA OOM fixture/);
        assert.ok(!combined.includes(apiKey));
        assert.ok(!combined.includes(adminToken));
        return true;
      }
    );
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Regressao: colab-gemma4.py compila e write_bootstrap_state grava JSON limpo sem segredos', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'mc-colab-py-'));
  try {
    const pyExe = process.platform === 'win32' ? 'python' : 'python3';
    await execFileAsync(pyExe, ['-m', 'py_compile', pyPath], { windowsHide: true });

    const statePath = path.join(tmpDir, 'state.json');
    const script = `
import importlib.util, json, pathlib
spec = importlib.util.spec_from_file_location('colab_gemma4', ${JSON.stringify(pyPath)})
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)
mod.BOOTSTRAP_STATE = pathlib.Path(${JSON.stringify(statePath)})
mod.write_bootstrap_state('running', 'loading_model', port=8081, vram={'used_mib': 1234})
print(pathlib.Path(${JSON.stringify(statePath)}).read_text(encoding='utf-8'))
`;
    const res = await execFileAsync(pyExe, ['-c', script], { windowsHide: true });
    const parsed = JSON.parse(res.stdout);
    assert.equal(parsed.status, 'running');
    assert.equal(parsed.stage, 'loading_model');
    assert.equal(parsed.port, 8081);
    assert.equal(parsed.vram.used_mib, 1234);
    assert.equal('apiKey' in parsed, false);
    assert.equal('adminToken' in parsed, false);

    // Verify http_get_status sets a custom User-Agent (avoids Cloudflare 1010 block on Python-urllib)
    const uaServer = http.createServer((req, res2) => {
      res2.writeHead(200, { 'Content-Type': 'application/json' });
      res2.end(JSON.stringify({ ua: req.headers['user-agent'] || '' }));
    });
    await new Promise((resolve) => uaServer.listen(0, '127.0.0.1', resolve));
    try {
      const uaPort = uaServer.address().port;
      const uaScript = `
import importlib.util, json
spec = importlib.util.spec_from_file_location('colab_gemma4', ${JSON.stringify(pyPath)})
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)
status, body = mod.http_get_status('http://127.0.0.1:${uaPort}/health')
print(json.dumps({'status': status, 'body': json.loads(body)}))
`;
      const uaRes = await execFileAsync(pyExe, ['-c', uaScript], { windowsHide: true });
      const uaParsed = JSON.parse(uaRes.stdout);
      assert.equal(uaParsed.status, 200);
      assert.equal(uaParsed.body.ua, 'modularchat-colab-gemma4');
    } finally {
      await new Promise((resolve) => uaServer.close(resolve));
    }
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Regressao: start-colab-gemma4.ps1 encerra colab new travado e retenta com COLAB_CLI_REQUEST_TIMEOUT definido', { skip: process.platform !== 'win32' }, async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'mc-colab-hang-new-'));
  const apiKey = 'TEST_API_KEY_SECRET_HANG_12345';
  const adminToken = 'TEST_ADMIN_TOKEN_SECRET_HANG_67890';
  const gw = await startMockGateway(apiKey);
  try {
    const secretsFile = path.join(tmpDir, 'secrets.json');
    fs.writeFileSync(secretsFile, JSON.stringify({
      gatewayUrl: gw.url,
      apiKey,
      adminToken,
    }));
    const { shimCmd, stateFile } = createFakeColabFixture(tmpDir, 'hang_new');
    const res = await execFileAsync(
      process.env.MC_POWERSHELL_EXE || 'powershell.exe',
      [
        '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
        '-File', ps1Path,
        '-SecretsFile', secretsFile,
        '-ColabExe', shimCmd,
        '-CreateAttemptTimeoutSeconds', '2',
        '-CreateRequestTimeoutSeconds', '10',
        '-MaxCreateAttempts', '3',
        '-PollIntervalSeconds', '1',
        '-MaxStartupSeconds', '60',
      ],
      { windowsHide: true, timeout: 60000 }
    );
    const out = res.stdout + '\n' + res.stderr;
    assert.match(out, /encerrando tentativa travada/);
    assert.match(out, /Session READY/);
    assert.match(out, /\/health OK/);
    assert.match(out, /\/v1\/models OK: gemma-4-31b/);
    assert.ok(!out.includes(apiKey));
    assert.ok(!out.includes(adminToken));

    const counts = JSON.parse(fs.readFileSync(stateFile, 'utf8'));
    assert.equal(counts.newCalls, 2);
    assert.equal(counts.sawRequestTimeout, true);
  } finally {
    await gw.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Regressao: start-colab-gemma4.ps1 encerra poll travado por timeout e conclui na tentativa seguinte', { skip: process.platform !== 'win32' }, async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'mc-colab-hang-poll-'));
  const apiKey = 'TEST_API_KEY_SECRET_HPOLL_12345';
  const adminToken = 'TEST_ADMIN_TOKEN_SECRET_HPOLL_67890';
  const gw = await startMockGateway(apiKey);
  try {
    const secretsFile = path.join(tmpDir, 'secrets.json');
    fs.writeFileSync(secretsFile, JSON.stringify({
      gatewayUrl: gw.url,
      apiKey,
      adminToken,
    }));
    const { shimCmd, stateFile } = createFakeColabFixture(tmpDir, 'hang_poll');
    const res = await execFileAsync(
      process.env.MC_POWERSHELL_EXE || 'powershell.exe',
      [
        '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
        '-File', ps1Path,
        '-SecretsFile', secretsFile,
        '-ColabExe', shimCmd,
        '-CommandTimeoutSeconds', '2',
        '-PollIntervalSeconds', '1',
        '-MaxStartupSeconds', '60',
      ],
      { windowsHide: true, timeout: 60000 }
    );
    const out = res.stdout + '\n' + res.stderr;
    assert.match(out, /Conexao WebSocket oscilou;.*reconectando/);
    assert.match(out, /\/health OK/);
    assert.match(out, /\/v1\/models OK: gemma-4-31b/);
    assert.ok(!out.includes(apiKey));
    assert.ok(!out.includes(adminToken));

    const counts = JSON.parse(fs.readFileSync(stateFile, 'utf8'));
    assert.equal(counts.pollCalls, 3);
  } finally {
    await gw.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Regressao: start-colab-gemma4.ps1 resume 503 Service Unavailable sem despejar traceback Rich nas retentativas', { skip: process.platform !== 'win32' }, async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'mc-colab-503-'));
  const apiKey = 'TEST_API_KEY_SECRET_503_12345';
  const adminToken = 'TEST_ADMIN_TOKEN_SECRET_503_67890';
  const gw = await startMockGateway(apiKey);
  try {
    const secretsFile = path.join(tmpDir, 'secrets.json');
    fs.writeFileSync(secretsFile, JSON.stringify({
      gatewayUrl: gw.url,
      apiKey,
      adminToken,
    }));
    const { shimCmd, stateFile } = createFakeColabFixture(tmpDir, 'assign_503');
    const res = await execFileAsync(
      process.env.MC_POWERSHELL_EXE || 'powershell.exe',
      [
        '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
        '-File', ps1Path,
        '-SecretsFile', secretsFile,
        '-ColabExe', shimCmd,
        '-MaxCreateAttempts', '3',
        '-CreateRetryDelaysSeconds', '1',
        '-PollIntervalSeconds', '1',
        '-MaxStartupSeconds', '60',
      ],
      { windowsHide: true, timeout: 60000 }
    );
    const out = res.stdout + '\n' + res.stderr;
    assert.match(out, /Google Colab retornou 503 \(Service Unavailable\)/);
    assert.ok(!out.includes('_issue_request'), 'nao deve despejar traceback Rich em retentativa intermediaria');
    assert.match(out, /Session READY/);
    assert.match(out, /\/health OK/);
    assert.match(out, /\/v1\/models OK: gemma-4-31b/);
    assert.ok(!out.includes(apiKey));
    assert.ok(!out.includes(adminToken));

    const counts = JSON.parse(fs.readFileSync(stateFile, 'utf8'));
    assert.equal(counts.newCalls, 2);
  } finally {
    await gw.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Regressao: build_llama_command aplica flags de latencia L4 apenas quando suportadas no --help', async () => {
  const pyExe = process.platform === 'win32' ? 'python' : 'python3';
  const script = `
import importlib.util, json, types
spec = importlib.util.spec_from_file_location('colab_gemma4', ${JSON.stringify(pyPath)})
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)
mod.find_llama_binaries = lambda: {}

def run_case(help_stdout):
    mod.run_cmd = lambda cmd, check=False, capture=True, env=None: types.SimpleNamespace(returncode=0, stdout=help_stdout, stderr='')
    return mod.build_llama_command('/usr/local/bin/llama-server', 'DUMMY_KEY', 8081)

full_help = '''
  --no-mmproj              disable multimodal projector
  -np, --parallel N        number of slots
  --cache-reuse N          min chunk size for KV reuse
  -b, --batch-size N       logical max batch size
  -ub, --ubatch-size N     physical max batch size
  --alias STRING           model alias
'''
fallback_help = '''
  --no-mmproj-offload      keep mmproj on CPU
  -np N                    slots
'''
minimal_help = '  --port N\\n'

print(json.dumps({
    'full': run_case(full_help),
    'fallback': run_case(fallback_help),
    'minimal': run_case(minimal_help),
}))
`;
  const res = await execFileAsync(pyExe, ['-c', script], { windowsHide: true });
  const out = JSON.parse(res.stdout);

  assert.ok(out.full.includes('--no-mmproj'));
  assert.ok(!out.full.includes('--no-mmproj-offload'));
  assert.deepEqual(out.full.slice(out.full.indexOf('--parallel'), out.full.indexOf('--parallel') + 2), ['--parallel', '1']);
  assert.deepEqual(out.full.slice(out.full.indexOf('--cache-reuse'), out.full.indexOf('--cache-reuse') + 2), ['--cache-reuse', '256']);
  assert.deepEqual(out.full.slice(out.full.indexOf('--batch-size'), out.full.indexOf('--batch-size') + 2), ['--batch-size', '2048']);
  assert.deepEqual(out.full.slice(out.full.indexOf('--ubatch-size'), out.full.indexOf('--ubatch-size') + 2), ['--ubatch-size', '512']);
  assert.deepEqual(out.full.slice(out.full.indexOf('--alias'), out.full.indexOf('--alias') + 2), ['--alias', 'gemma-4-31b']);

  assert.ok(!out.fallback.includes('--no-mmproj'), 'nao deve confundir --no-mmproj-offload com --no-mmproj');
  assert.ok(out.fallback.includes('--no-mmproj-offload'));
  assert.deepEqual(out.fallback.slice(out.fallback.indexOf('-np'), out.fallback.indexOf('-np') + 2), ['-np', '1']);
  assert.ok(!out.fallback.includes('--cache-reuse'));

  assert.ok(!out.minimal.includes('--no-mmproj'));
  assert.ok(!out.minimal.includes('--parallel'));
  assert.ok(!out.minimal.includes('--cache-reuse'));
  assert.ok(!out.minimal.includes('--batch-size'));
  assert.ok(!out.minimal.includes('--ubatch-size'));
  assert.ok(!out.minimal.includes('--alias'));
});

test('Regressao: start-colab-gemma4.ps1 conclui pelo /health do gateway quando o WebSocket do Colab cai durante o carregamento', { skip: process.platform !== 'win32' }, async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'mc-colab-wsdead-'));
  const apiKey = 'TEST_API_KEY_SECRET_WSDEAD_12345';
  const adminToken = 'TEST_ADMIN_TOKEN_SECRET_WSDEAD_67890';
  // Check 1 = pre-launch (503 offline), Check 2 = poll failure 1 (503 loading), Check 3 = poll failure 2 (200 online!)
  const gw = await startMockGateway(apiKey, { initiallyHealthy: false, healthyAfterHealthChecks: 3 });
  try {
    const secretsFile = path.join(tmpDir, 'secrets.json');
    fs.writeFileSync(secretsFile, JSON.stringify({
      gatewayUrl: gw.url,
      apiKey,
      adminToken,
    }));
    const { shimCmd, stateFile } = createFakeColabFixture(tmpDir, 'ws_dead_gateway_ready');
    const res = await execFileAsync(
      process.env.MC_POWERSHELL_EXE || 'powershell.exe',
      [
        '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
        '-File', ps1Path,
        '-SecretsFile', secretsFile,
        '-ColabExe', shimCmd,
        '-PollIntervalSeconds', '1',
        '-MaxPollFailures', '5',
        '-MaxStartupSeconds', '60',
      ],
      { windowsHide: true, timeout: 60000 }
    );
    const out = res.stdout + '\n' + res.stderr;
    assert.match(out, /gateway ja esta online/);
    assert.match(out, /\/health OK/);
    assert.match(out, /\/v1\/models OK: gemma-4-31b/);
    assert.ok(!out.includes(apiKey));
    assert.ok(!out.includes(adminToken));

    const counts = JSON.parse(fs.readFileSync(stateFile, 'utf8'));
    assert.equal(counts.pollCalls, 2);
  } finally {
    await gw.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Regressao: colab-gemma4.py usa --protocol http2 no cloudflared e watchdog recria tunel em erro 530', async () => {
  const pyExe = process.platform === 'win32' ? 'python' : 'python3';
  const script = `
import importlib.util, json, pathlib, types
spec = importlib.util.spec_from_file_location('colab_gemma4', ${JSON.stringify(pyPath)})
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

# 1. Verify --protocol http2 when supported by cloudflared tunnel --help
mod.run_cmd = lambda cmd, check=False, capture=True, env=None: types.SimpleNamespace(
    returncode=0,
    stdout='  --protocol value  Protocol to use (auto, http2, quic)\\n',
    stderr='',
)
cmd_quick = mod.build_cloudflared_command('/usr/bin/cloudflared', '', 8081)
cmd_named = mod.build_cloudflared_command('/usr/bin/cloudflared', 'TOK', 8081)

# 2. Verify run_supervisor restarts cloudflared when gateway returns 530 three times while llama is 200
restarts = []
class AliveProc:
    def poll(self):
        return None

gw_responses = [(530, 'error code: 1033'), (530, 'error code: 1033'), (530, 'error code: 1033'), (200, '{"ok": true}')]
def fake_http_get(url, timeout=5.0, headers=None):
    if url.startswith('http://127.0.0.1:'):
        return 200, '{"status":"ok"}'
    return gw_responses.pop(0) if gw_responses else (200, '{"ok": true}')

mod.http_get_status = fake_http_get
mod.stop_existing_services = lambda stop_llama=True, stop_cloudflared=True: None
mod.query_gpu_vram = lambda: {'name': 'NVIDIA L4', 'used_mib': 19600, 'total_mib': 23034, 'util_pct': 0}
mod.write_bootstrap_state = lambda *a, **kw: {}
def fake_start_cf(cf_bin, token, port, gateway_url='', admin_token=''):
    restarts.append((port, gateway_url))
    return AliveProc(), 'https://fresh.trycloudflare.com'
mod.start_cloudflared = fake_start_cf

mod.run_supervisor(
    '/usr/bin/llama',
    '/usr/bin/cloudflared',
    'KEY',
    '',
    8081,
    'https://gw.example.workers.dev',
    'ADMIN',
    AliveProc(),
    interval=0.01,
    max_cycles=4,
)

print(json.dumps({
    'cmd_quick': cmd_quick,
    'cmd_named': cmd_named,
    'restarts': restarts,
}))
`;
  const res = await execFileAsync(pyExe, ['-c', script], { windowsHide: true });
  const lines = res.stdout.trim().split(/\r?\n/);
  assert.ok(lines.some((l) => l.includes('[watchdog] Tunnel/gateway unhealthy')));
  const out = JSON.parse(lines[lines.length - 1]);
  assert.deepEqual(
    out.cmd_quick.slice(out.cmd_quick.indexOf('--protocol'), out.cmd_quick.indexOf('--protocol') + 2),
    ['--protocol', 'http2']
  );
  assert.deepEqual(
    out.cmd_named.slice(out.cmd_named.indexOf('--protocol'), out.cmd_named.indexOf('--protocol') + 2),
    ['--protocol', 'http2']
  );
  assert.equal(out.restarts.length, 1, 'watchdog deve recriar cloudflared apos 3 erros 530');
  assert.deepEqual(out.restarts[0], [8081, 'https://gw.example.workers.dev']);
});

test('Regressao: start-colab-gemma4.ps1 -KeepAlive envia heartbeats e start-gemma4.bat ativa -KeepAlive no [1]', { skip: process.platform !== 'win32' }, async () => {
  const batText = fs.readFileSync(path.join(projectRoot, 'start-gemma4.bat'), 'utf8');
  assert.match(batText, /if "%~1"=="1" set "ARGS=-KeepAlive"/);
  assert.match(batText, /if \/i "%~1"=="start" set "ARGS=-KeepAlive"/);
  assert.match(batText, /set "ARGS=-KeepAlive"/);

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'mc-colab-ka-'));
  const apiKey = 'TEST_API_KEY_SECRET_KA_12345';
  const adminToken = 'TEST_ADMIN_TOKEN_SECRET_KA_67890';
  const gw = await startMockGateway(apiKey);
  try {
    const secretsFile = path.join(tmpDir, 'secrets.json');
    fs.writeFileSync(secretsFile, JSON.stringify({
      gatewayUrl: gw.url,
      apiKey,
      adminToken,
    }));
    const { shimCmd, stateFile } = createFakeColabFixture(tmpDir, 'reconnect');
    const res = await execFileAsync(
      process.env.MC_POWERSHELL_EXE || 'powershell.exe',
      [
        '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
        '-File', ps1Path,
        '-SecretsFile', secretsFile,
        '-ColabExe', shimCmd,
        '-PollIntervalSeconds', '1',
        '-MaxStartupSeconds', '60',
        '-KeepAlive',
        '-KeepAliveIntervalSeconds', '1',
        '-KeepAliveMaxCycles', '2',
      ],
      { windowsHide: true, timeout: 60000 }
    );
    const out = res.stdout + '\n' + res.stderr;
    assert.match(out, /MANTENHA ESTA JANELA ABERTA/);
    assert.match(out, /ciclo=1 \|.*kernel=ok \| gateway=ok/);
    assert.match(out, /ciclo=2 \|.*kernel=ok \| gateway=ok/);
    assert.ok(!out.includes(apiKey));
    assert.ok(!out.includes(adminToken));

    const counts = JSON.parse(fs.readFileSync(stateFile, 'utf8'));
    assert.equal(counts.keepAliveCalls, 2);
  } finally {
    await gw.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Regressao: start-colab-gemma4.ps1 retenta /health transitorio pos-boot antes de entrar em -KeepAlive', { skip: process.platform !== 'win32' }, async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'mc-colab-verify-retry-'));
  const apiKey = 'TEST_API_KEY_SECRET_VRETRY_12345';
  const adminToken = 'TEST_ADMIN_TOKEN_SECRET_VRETRY_67890';
  // Check 1 = pre-launch (503), Check 2 = poll #2 failure check (503), Check 3 = verify attempt 1 (503 blip), Check 4 = verify attempt 2 (200)
  const gw = await startMockGateway(apiKey, { initiallyHealthy: false, healthyAfterHealthChecks: 4 });
  try {
    const secretsFile = path.join(tmpDir, 'secrets.json');
    fs.writeFileSync(secretsFile, JSON.stringify({
      gatewayUrl: gw.url,
      apiKey,
      adminToken,
    }));
    const { shimCmd, stateFile } = createFakeColabFixture(tmpDir, 'reconnect');
    const res = await execFileAsync(
      process.env.MC_POWERSHELL_EXE || 'powershell.exe',
      [
        '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
        '-File', ps1Path,
        '-SecretsFile', secretsFile,
        '-ColabExe', shimCmd,
        '-PollIntervalSeconds', '1',
        '-MaxStartupSeconds', '60',
        '-KeepAlive',
        '-KeepAliveIntervalSeconds', '1',
        '-KeepAliveMaxCycles', '1',
      ],
      { windowsHide: true, timeout: 60000 }
    );
    const out = res.stdout + '\n' + res.stderr;
    assert.match(out, /\/health OK/);
    assert.match(out, /ciclo=1 \|.*kernel=ok \| gateway=ok/);
    assert.ok(!out.includes(apiKey));
    assert.ok(!out.includes(adminToken));

    const counts = JSON.parse(fs.readFileSync(stateFile, 'utf8'));
    assert.equal(counts.keepAliveCalls, 1);
  } finally {
    await gw.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Regressao: colab-gemma4.py forca TUNNEL_TRANSPORT_PROTOCOL=http2, detecta --protocol em tunnel run --help e envia DELETE no clear_upstream', async () => {
  const pyExe = process.platform === 'win32' ? 'python' : 'python3';
  const calls = [];
  const adminServer = http.createServer((req, res) => {
    calls.push({ method: req.method, url: req.url, token: req.headers['x-admin-token'] });
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ ok: true, cleared: true }));
  });
  await new Promise((resolve) => adminServer.listen(0, '127.0.0.1', resolve));
  try {
    const port = adminServer.address().port;
    const script = `
import importlib.util, json, types
spec = importlib.util.spec_from_file_location('colab_gemma4', ${JSON.stringify(pyPath)})
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

# cloudflared 2026.12 omits --protocol from 'tunnel --help' and exposes it under 'tunnel run --help'
def fake_run(cmd, check=False, capture=True, env=None):
    if cmd[1:] == ['tunnel', '--help']:
        return types.SimpleNamespace(returncode=0, stdout='Usage: cloudflared tunnel\\n', stderr='')
    if cmd[1:] == ['tunnel', 'run', '--help']:
        return types.SimpleNamespace(returncode=0, stdout='  --protocol value  Protocol to use (auto, http2, quic)\\n', stderr='')
    return types.SimpleNamespace(returncode=0, stdout='', stderr='')

mod.run_cmd = fake_run
cmd = mod.build_cloudflared_command('/usr/bin/cloudflared', '', 8081)
cf_env = mod.cloudflared_env()
mod.clear_upstream('http://127.0.0.1:${port}', 'ADMIN_TOK_TEST')
print(json.dumps({'cmd': cmd, 'proto_env': cf_env.get('TUNNEL_TRANSPORT_PROTOCOL')}))
`;
    const res = await execFileAsync(pyExe, ['-c', script], { windowsHide: true });
    const parsed = JSON.parse(res.stdout.trim());
    assert.equal(parsed.proto_env, 'http2');
    assert.deepEqual(
      parsed.cmd.slice(parsed.cmd.indexOf('--protocol'), parsed.cmd.indexOf('--protocol') + 2),
      ['--protocol', 'http2']
    );
    assert.deepEqual(calls, [{ method: 'DELETE', url: '/_admin/upstream', token: 'ADMIN_TOK_TEST' }]);
  } finally {
    await new Promise((resolve) => adminServer.close(resolve));
  }
});

test('Regressao: Worker colab-gateway-worker.js usa Durable Object sem cache stale de KV, limpa via DELETE e trata 530 com retry + JSON 503', async () => {
  const { default: worker, UpstreamState } = await import('../scripts/colab-gateway-worker.js');

  // Fake DO + stale KV fixture
  const doStore = new Map();
  const doInstance = new UpstreamState({
    storage: {
      get: async (k) => doStore.get(k),
      put: async (k, v) => doStore.set(k, v),
      delete: async (k) => doStore.delete(k),
    },
  });
  const kvStore = new Map([['upstream', JSON.stringify({ upstream: 'https://stale-dead.trycloudflare.com', updatedAt: '2026-01-01T00:00:00Z' })]]);
  const env = {
    ADMIN_TOKEN: 'admin-secret',
    LLM_API_KEY: 'llm-secret',
    TUNNEL_RETRY_DELAY_MS: '1',
    UPSTREAM_DO: {
      idFromName: (name) => name,
      get: () => ({ fetch: (url, init) => doInstance.fetch(new Request(url, init)) }),
    },
    STATE: {
      get: async (k, type) => {
        const raw = kvStore.get(k);
        if (!raw) return null;
        return type === 'json' ? JSON.parse(raw) : raw;
      },
      put: async (k, v) => kvStore.set(k, v),
      delete: async (k) => kvStore.delete(k),
    },
  };

  const origFetch = globalThis.fetch;
  let fetchedUrls = [];
  let mode = '530_then_recover';

  globalThis.fetch = async (url, init) => {
    fetchedUrls.push(String(url));
    if (mode === '530_then_recover') {
      if (String(url).startsWith('https://stale-dead.trycloudflare.com')) {
        // Simulate watchdog updating DO to a fresh tunnel while request retries
        await worker.fetch(new Request('https://gw.test/_admin/upstream', {
          method: 'POST',
          headers: { 'X-Admin-Token': 'admin-secret', 'Content-Type': 'application/json' },
          body: JSON.stringify({ upstream: 'https://fresh-live.trycloudflare.com' }),
        }), env);
        return new Response('<html>error code: 1033</html>', { status: 530 });
      }
      return Response.json({ choices: [{ message: { content: 'OK' } }] });
    }
    if (mode === 'always_530') {
      return new Response('<html>error code: 1033</html>', { status: 530 });
    }
    return Response.json({ ok: true });
  };

  try {
    // 1. Upstream returns 530 on first attempt; DO updates -> retry succeeds with 200 OK
    const r1 = await worker.fetch(new Request('https://gw.test/v1/chat/completions', {
      method: 'POST',
      headers: { Authorization: 'Bearer llm-secret', 'Content-Type': 'application/json' },
      body: JSON.stringify({ model: 'gemma-4-31b', messages: [{ role: 'user', content: 'hi' }] }),
    }), env);
    assert.equal(r1.status, 200);
    assert.deepEqual(fetchedUrls, [
      'https://stale-dead.trycloudflare.com/v1/chat/completions',
      'https://fresh-live.trycloudflare.com/v1/chat/completions',
    ]);

    // 2. Persistent 530 returns clean JSON 503 with COLAB_TUNNEL_530 instead of raw HTML 530
    mode = 'always_530';
    const r2 = await worker.fetch(new Request('https://gw.test/v1/chat/completions', {
      method: 'POST',
      headers: { Authorization: 'Bearer llm-secret', 'Content-Type': 'application/json' },
      body: JSON.stringify({ model: 'gemma-4-31b', messages: [{ role: 'user', content: 'hi' }] }),
    }), env);
    assert.equal(r2.status, 503);
    const body2 = await r2.json();
    assert.equal(body2.error.code, 'COLAB_TUNNEL_530');
    assert.equal(body2.error.upstreamStatus, 530);

    // 3. DELETE /_admin/upstream clears DO even if stale KV somehow reappears
    kvStore.set('upstream', JSON.stringify({ upstream: 'https://stale-kv-ghost.trycloudflare.com' }));
    const del = await worker.fetch(new Request('https://gw.test/_admin/upstream', {
      method: 'DELETE',
      headers: { 'X-Admin-Token': 'admin-secret' },
    }), env);
    assert.equal(del.status, 200);

    const hOffline = await worker.fetch(new Request('https://gw.test/health'), env);
    assert.equal(hOffline.status, 503);
    const hBody = await hOffline.json();
    assert.equal(hBody.status, 'offline');
  } finally {
    globalThis.fetch = origFetch;
  }
});

test('Regressao: start-colab-gemma4.ps1 -SwitchAccount faz logout + login interativo sem secrets e start-gemma4.bat expoe opcao [4]', { skip: process.platform !== 'win32' }, async () => {
  const batText = fs.readFileSync(path.join(projectRoot, 'start-gemma4.bat'), 'utf8');
  assert.match(batText, /if "%~1"=="4" set "ARGS=-SwitchAccount"/);
  assert.match(batText, /if \/i "%~1"=="login" set "ARGS=-SwitchAccount"/);
  assert.match(batText, /if \/i "%~1"=="conta" set "ARGS=-SwitchAccount"/);
  assert.match(batText, /choice \/c 1234 /);
  assert.match(batText, /if errorlevel 4 \(\r?\n\s*set "ARGS=-SwitchAccount"/);

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'mc-colab-switch-'));
  try {
    const missingSecrets = path.join(tmpDir, 'does-not-exist-secrets.json');
    const { shimCmd, stateFile } = createFakeColabFixture(tmpDir, 'switch_account');
    const res = await execFileAsync(
      process.env.MC_POWERSHELL_EXE || 'powershell.exe',
      [
        '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
        '-File', ps1Path,
        '-SecretsFile', missingSecrets,
        '-ColabExe', shimCmd,
        '-SwitchAccount',
      ],
      { windowsHide: true, timeout: 30000 }
    );
    const out = res.stdout + '\n' + res.stderr;
    assert.match(out, /\[colab\] Logged out\./);
    assert.match(out, /https:\/\/accounts\.google\.com\/o\/oauth2\/auth/);
    assert.match(out, /Email:\s+nova-conta@example\.com/);
    assert.match(out, /Current balance: 100\.00 compute units/);

    const counts = JSON.parse(fs.readFileSync(stateFile, 'utf8'));
    assert.deepEqual(counts.callOrder, ['logout', 'whoami', 'usage']);
    assert.equal(counts.sessionsCalls, 0);
    assert.equal(counts.newCalls, 0);

    // Combining -SwitchAccount with -Stop must fail immediately
    await assert.rejects(
      () => execFileAsync(
        process.env.MC_POWERSHELL_EXE || 'powershell.exe',
        [
          '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
          '-File', ps1Path,
          '-ColabExe', shimCmd,
          '-SwitchAccount',
          '-Stop',
        ],
        { windowsHide: true, timeout: 15000 }
      ),
      /Choose only one of -Stop, -Status, or -SwitchAccount/
    );

    // Failed logout must stop before calling whoami
    const failDir = path.join(tmpDir, 'logout-fail');
    fs.mkdirSync(failDir);
    const failFixture = createFakeColabFixture(failDir, 'logout_fail');
    await assert.rejects(
      () => execFileAsync(
        process.env.MC_POWERSHELL_EXE || 'powershell.exe',
        [
          '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
          '-File', ps1Path,
          '-ColabExe', failFixture.shimCmd,
          '-SwitchAccount',
        ],
        { windowsHide: true, timeout: 15000 }
      ),
      /Failed to sign out of Google Colab CLI/
    );
    const failCounts = JSON.parse(fs.readFileSync(failFixture.stateFile, 'utf8'));
    assert.deepEqual(failCounts.callOrder, ['logout']);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Regressao: start-colab-gemma4.ps1 verifica/autentica conta via whoami interativo antes de sessions/new e aborta se falhar', { skip: process.platform !== 'win32' }, async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'mc-colab-auth-'));
  const apiKey = 'TEST_API_KEY_SECRET_AUTH_12345';
  const adminToken = 'TEST_ADMIN_TOKEN_SECRET_AUTH_67890';
  const gw = await startMockGateway(apiKey);
  try {
    const secretsFile = path.join(tmpDir, 'secrets.json');
    fs.writeFileSync(secretsFile, JSON.stringify({
      gatewayUrl: gw.url,
      apiKey,
      adminToken,
    }));

    // 1. When whoami fails (unauthenticated/cancelled), abort before calling sessions or new
    const failDir = path.join(tmpDir, 'whoami-fail');
    fs.mkdirSync(failDir);
    const failFix = createFakeColabFixture(failDir, 'whoami_fail');
    await assert.rejects(
      () => execFileAsync(
        process.env.MC_POWERSHELL_EXE || 'powershell.exe',
        [
          '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
          '-File', ps1Path,
          '-SecretsFile', secretsFile,
          '-ColabExe', failFix.shimCmd,
          '-PollIntervalSeconds', '1',
          '-MaxStartupSeconds', '30',
        ],
        { windowsHide: true, timeout: 30000 }
      ),
      /Falha ao autenticar\/verificar conta Google Colab/
    );
    const failCounts = JSON.parse(fs.readFileSync(failFix.stateFile, 'utf8'));
    assert.deepEqual(failCounts.callOrder, ['whoami']);
    assert.equal(failCounts.sessionsCalls, 0);
    assert.equal(failCounts.newCalls, 0);

    // 2. When whoami writes OAuth URL to stderr and succeeds, startup proceeds normally without PowerShell NativeCommandError
    const okDir = path.join(tmpDir, 'whoami-ok');
    fs.mkdirSync(okDir);
    const okFix = createFakeColabFixture(okDir, 'whoami_oauth_stderr');
    const res = await execFileAsync(
      process.env.MC_POWERSHELL_EXE || 'powershell.exe',
      [
        '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
        '-File', ps1Path,
        '-SecretsFile', secretsFile,
        '-ColabExe', okFix.shimCmd,
        '-PollIntervalSeconds', '1',
        '-MaxStartupSeconds', '60',
      ],
      { windowsHide: true, timeout: 60000 }
    );
    const out = res.stdout + '\n' + res.stderr;
    assert.match(out, /https:\/\/accounts\.google\.com\/o\/oauth2\/auth/);
    assert.match(out, /Email:\s+nova-conta@example\.com/);
    assert.match(out, /\/health OK/);
    assert.ok(!out.includes(apiKey));
    assert.ok(!out.includes(adminToken));

    const okCounts = JSON.parse(fs.readFileSync(okFix.stateFile, 'utf8'));
    assert.equal(okCounts.callOrder[0], 'whoami');
    assert.equal(okCounts.callOrder[1], 'sessions');
  } finally {
    await gw.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});



