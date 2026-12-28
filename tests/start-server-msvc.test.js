import test from 'node:test';
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';

test('start-server: Find-MsvcDevCmd ignora toolset MSVC stub e seleciona toolset com link.exe', { skip: process.platform !== 'win32' }, async () => {
  const result = await promisify(execFile)(
    process.env.MC_POWERSHELL_EXE || 'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', fileURLToPath(new URL('./start-server-msvc.ps1', import.meta.url))],
    { windowsHide: true, timeout: 60000, maxBuffer: 128 * 1024 }
  );
  assert.match(result.stdout, /MSVC start-server tests passed/);
});
