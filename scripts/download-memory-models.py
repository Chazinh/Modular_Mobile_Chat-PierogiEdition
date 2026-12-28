"""Download pinned GGUF artifacts with publisher SHA-256 verification."""
import argparse
import hashlib
import json
import os
import pathlib
import urllib.request

PRESETS = {
    'qwen3.5-4b-q6': ('unsloth/Qwen3.5-4B-GGUF', 'Qwen3.5-4B-Q6_K.gguf'),
    'qwen3.5-4b-q5': ('unsloth/Qwen3.5-4B-GGUF', 'Qwen3.5-4B-Q5_K_M.gguf'),
    'deepseek-v4-4b-q6': (
        'mradermacher/DeepSeek-V4-Pro-Qwen3.5-4B-UNCENSORED-heretic-GGUF',
        'DeepSeek-V4-Pro-Qwen3.5-4B-UNCENSORED-heretic.Q6_K.gguf',
    ),
    'qwen3.5-9b': ('unsloth/Qwen3.5-9B-GGUF', 'Qwen3.5-9B-Q4_K_M.gguf'),
}
EMBED_MODEL = ('ggml-org/embeddinggemma-300M-GGUF', 'embeddinggemma-300M-Q8_0.gguf')


def parse_args():
    parser = argparse.ArgumentParser(
        description='Baixa e verifica (SHA-256) os modelos GGUF locais do ModularChat via Hugging Face.'
    )
    parser.add_argument(
        '--preset',
        choices=sorted(PRESETS.keys()),
        default='deepseek-v4-4b-q6',
        help='Preset do modelo de memória local (padrão: deepseek-v4-4b-q6, 3,32 GiB, sem censura, ideal para 6 GB VRAM).',
    )
    parser.add_argument(
        '--install-pc',
        action='store_true',
        help='Instala diretamente em %%USERPROFILE%%\\ModularChat-local\\models (ou MC_LOCAL_HOME\\models).',
    )
    parser.add_argument(
        '--dest',
        type=pathlib.Path,
        default=None,
        help='Pasta de destino customizada (sobrescreve --install-pc e data/model-staging).',
    )
    parser.add_argument(
        '--skip-embed',
        action='store_true',
        help='Não baixa o modelo de embeddings (útil quando embeddinggemma-300M-Q8_0.gguf já está instalado).',
    )
    return parser.parse_args()


def resolve_dest(args) -> pathlib.Path:
    if args.dest is not None:
        return args.dest
    if args.install_pc:
        home = pathlib.Path(os.environ.get('MC_LOCAL_HOME', str(pathlib.Path.home() / 'ModularChat-local')))
        return home / 'models'
    return pathlib.Path(__file__).resolve().parents[1] / 'data' / 'model-staging'


def main():
    args = parse_args()
    dest = resolve_dest(args)
    dest.mkdir(parents=True, exist_ok=True)
    models = [PRESETS[args.preset]]
    embed_target = dest / EMBED_MODEL[1]
    if not args.skip_embed and not (args.install_pc and embed_target.exists()):
        models.append(EMBED_MODEL)

    manifest = []
    for repo, name in models:
        with urllib.request.urlopen(f'https://huggingface.co/api/models/{repo}?blobs=true', timeout=40) as response:
            meta = json.load(response)
        file = next(f for f in meta['siblings'] if f['rfilename'].lower() == name.lower())
        name = file['rfilename']
        assert pathlib.Path(name).name == name
        sha = file['lfs']['sha256']
        target = dest / name
        url = f'https://huggingface.co/{repo}/resolve/{meta["sha"]}/{name}'
        if not target.exists():
            part = target.with_suffix('.part')
            digest = hashlib.sha256()
            print(f'Download: {name} ({file["size"]} bytes) -> {target}', flush=True)
            with urllib.request.urlopen(url, timeout=60) as response, part.open('wb') as out:
                while block := response.read(4 * 1024 * 1024):
                    digest.update(block)
                    out.write(block)
            if digest.hexdigest() != sha or part.stat().st_size != file['size']:
                raise RuntimeError(f'Checksum mismatch: {name}')
            part.replace(target)
        with target.open('rb') as stream:
            assert hashlib.file_digest(stream, 'sha256').hexdigest() == sha
        manifest.append(dict(repo=repo, revision=meta['sha'], filename=name, sha256=sha, size=target.stat().st_size, url=url))
        print(f'Verified: {target}', flush=True)

    manifest_path = dest / 'manifest.json'
    manifest_path.write_text(json.dumps(manifest, indent=2), encoding='utf-8')


if __name__ == '__main__':
    main()
