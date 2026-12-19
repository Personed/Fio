#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
out="ops/probes"
mkdir -p "$out"

write_probe() {
  local name="$1"
  local source="$out/$name.s"
  cat >"$source"
  as --64 -o "$out/$name.o" "$source"
  ld -m elf_x86_64 -static -o "$out/$name.bin" "$out/$name.o"
  file "$out/$name.bin" | grep -q 'statically linked' || {
    echo "sonda $name não ficou estática" >&2
    exit 1
  }
}

write_probe success <<'ASM'
.intel_syntax noprefix
.global _start
_start:
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + message]
  mov rdx, 9
  syscall
  mov rax, 60
  mov rdi, 42
  syscall
message:
  .ascii "probe-ok\n"
ASM

write_probe large_success <<'ASM'
.intel_syntax noprefix
.global _start
_start:
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + message]
  mov rdx, 9
  syscall
  mov rax, 60
  mov rdi, 43
  syscall
message:
  .ascii "large-ok\n"
  .zero 204800
ASM

write_probe loop <<'ASM'
.intel_syntax noprefix
.global _start
_start:
  jmp _start
ASM

write_probe fork_saturation <<'ASM'
.intel_syntax noprefix
.global _start
_start:
  xor rbx, rbx
fork_loop:
  cmp rbx, 20
  jge sleep_loop
  mov rax, 57
  syscall
  test rax, rax
  jz sleep_loop
  inc rbx
  jmp fork_loop
sleep_loop:
  mov rax, 35
  lea rdi, [rip + duration]
  xor rsi, rsi
  syscall
  jmp sleep_loop
duration:
  .quad 10, 0
ASM

write_probe memory <<'ASM'
.intel_syntax noprefix
.global _start
_start:
  mov rax, 9
  xor rdi, rdi
  mov rsi, 67108864
  mov rdx, 3
  mov r10, 34
  mov r8, -1
  xor r9, r9
  syscall
  test rax, rax
  js memory_blocked
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + open_message]
  mov rdx, 12
  syscall
  mov rax, 60
  xor rdi, rdi
  syscall
memory_blocked:
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + blocked_message]
  mov rdx, 15
  syscall
  mov rax, 60
  mov rdi, 14
  syscall
open_message:
  .ascii "memory-open\n"
blocked_message:
  .ascii "memory-blocked\n"
ASM

write_probe disk <<'ASM'
.intel_syntax noprefix
.global _start
_start:
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + start_message]
  mov rdx, 11
  syscall
  mov rax, 257
  mov rdi, -100
  lea rsi, [rip + path]
  mov rdx, 577
  mov r10, 420
  syscall
  test rax, rax
  js open_failed
  mov rdi, rax
  mov rbx, 300
write_loop:
  mov rax, 1
  lea rsi, [rip + buffer]
  mov rdx, 4096
  syscall
  test rax, rax
  jle write_failed
  dec rbx
  jnz write_loop
  mov rax, 60
  xor rdi, rdi
  syscall
write_failed:
  mov rax, 60
  mov rdi, 16
  syscall
open_failed:
  mov rax, 60
  mov rdi, 15
  syscall
start_message:
  .ascii "disk-start\n"
path:
  .asciz "blob"
buffer:
  .zero 4096
ASM

write_probe args_echo <<'ASM'
.intel_syntax noprefix
.global _start
_start:
  mov rbx, [rsp]
  cmp rbx, 3
  jne bad
  mov rsi, [rsp + 16]
  cmp byte ptr [rsi], 97
  jne bad
  mov rsi, [rsp + 24]
  cmp byte ptr [rsi], 98
  jne bad
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + message]
  mov rdx, 8
  syscall
  mov rax, 60
  mov rdi, 45
  syscall
bad:
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + bad_message]
  mov rdx, 9
  syscall
  mov rax, 60
  mov rdi, 24
  syscall
message:
  .ascii "args-ok\n"
bad_message:
  .ascii "args-bad\n"
ASM

write_probe package_success <<'ASM'
.intel_syntax noprefix
.global _start
_start:
  mov rax, 257
  mov rdi, -100
  lea rsi, [rip + path]
  xor rdx, rdx
  xor r10, r10
  syscall
  test rax, rax
  js open_missing
  mov rdi, rax
  mov rax, 0
  lea rsi, [rip + buffer]
  mov rdx, 1
  syscall
  cmp rax, 1
  jne read_missing
  cmp byte ptr [rip + buffer], 55
  jne wrong_answer
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + message]
  mov rdx, 11
  syscall
  mov rax, 60
  mov rdi, 44
  syscall
open_missing:
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + open_message]
  mov rdx, 18
  syscall
  mov rax, 60
  mov rdi, 21
  syscall
read_missing:
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + read_message]
  mov rdx, 18
  syscall
  mov rax, 60
  mov rdi, 22
  syscall
wrong_answer:
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + wrong_message]
  mov rdx, 14
  syscall
  mov rax, 60
  mov rdi, 23
  syscall
message:
  .ascii "package-ok\n"
open_message:
  .ascii "package-open-miss\n"
read_message:
  .ascii "package-read-miss\n"
wrong_message:
  .ascii "package-wrong\n"
path:
  .asciz "data/answer.txt"
.section .data
buffer:
  .zero 1
ASM

write_probe network <<'ASM'
.intel_syntax noprefix
.global _start
_start:
  mov rax, 41
  mov rdi, 2
  mov rsi, 1
  xor rdx, rdx
  syscall
  test rax, rax
  js socket_failed
  mov rdi, rax
  lea rsi, [rip + address]
  mov rdx, 16
  mov rax, 42
  syscall
  test rax, rax
  js blocked
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + open_message]
  mov rdx, 13
  syscall
  mov rax, 60
  xor rdi, rdi
  syscall
blocked:
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + blocked_message]
  mov rdx, 16
  syscall
  mov rax, 60
  mov rdi, 13
  syscall
socket_failed:
  mov rax, 60
  mov rdi, 10
  syscall
open_message:
  .ascii "network-open\n"
blocked_message:
  .ascii "network-blocked\n"
address:
  .byte 2, 0, 0, 80, 10, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0
ASM

package_dir="$out/package-tree"
rm -rf "$package_dir"
mkdir -p "$package_dir/data"
cp "$out/package_success.bin" "$package_dir/package_success.bin"
printf '7' >"$package_dir/data/answer.txt"
tar --format=ustar --sort=name --mtime='@0' --owner=0 --group=0 --numeric-owner   -cf "$out/package.tar" -C "$package_dir" package_success.bin data
tar -tf "$out/package.tar" | grep -q '^data/answer.txt$'
python3 - "$out/package_bad.tar" "$out/package_link.tar" "$out/package.tar" "$out/package_checksum.tar" <<'PYTAR'
import io, shutil, sys, tarfile
bad_path, link_path, valid_path, checksum_path = sys.argv[1:5]
with tarfile.open(bad_path, "w", format=tarfile.USTAR_FORMAT) as archive:
    info = tarfile.TarInfo("../evil")
    payload = b"x"
    info.size = len(payload)
    info.mode = 0o400
    archive.addfile(info, io.BytesIO(payload))
with tarfile.open(link_path, "w", format=tarfile.USTAR_FORMAT) as archive:
    info = tarfile.TarInfo("data/passwd-link")
    info.type = tarfile.SYMTYPE
    info.linkname = "/etc/passwd"
    archive.addfile(info)
shutil.copyfile(valid_path, checksum_path)
with open(checksum_path, "r+b") as archive:
    archive.seek(10)
    original = archive.read(1)
    archive.seek(10)
    archive.write(bytes([original[0] ^ 1]))
PYTAR
rm -rf "$package_dir"

sha256sum "$out"/*.bin "$out/package.tar" "$out/package_bad.tar" "$out/package_link.tar" "$out/package_checksum.tar"

write_probe artifact_success <<'ASM'
.intel_syntax noprefix
.global _start
_start:
  mov rax, 258
  mov rdi, -100
  lea rsi, [rip + outdir]
  mov rdx, 448
  syscall
  mov rax, 257
  mov rdi, -100
  lea rsi, [rip + artifact_path]
  mov rdx, 577
  mov r10, 420
  syscall
  test rax, rax
  js open_failed
  mov rbx, rax
  mov r12d, 30
write_loop:
  mov rax, 1
  mov rdi, rbx
  lea rsi, [rip + buffer]
  mov rdx, 4096
  syscall
  test rax, rax
  jle write_failed
  dec r12d
  jnz write_loop
  mov rax, 3
  mov rdi, rbx
  syscall
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + message]
  mov rdx, 12
  syscall
  mov rax, 60
  mov rdi, 46
  syscall
write_failed:
  mov rax, 60
  mov rdi, 16
  syscall
open_failed:
  mov rax, 60
  mov rdi, 15
  syscall
message:
  .ascii "artifact-ok\n"
outdir:
  .asciz "out"
artifact_path:
  .asciz "out/blob.bin"
buffer:
  .zero 4096
ASM

write_probe artifact_link <<'ASM'
.intel_syntax noprefix
.global _start
_start:
  mov rax, 258
  mov rdi, -100
  lea rsi, [rip + outdir]
  mov rdx, 448
  syscall
  mov rax, 266
  lea rdi, [rip + target]
  mov rsi, -100
  lea rdx, [rip + linkpath]
  syscall
  mov rax, 1
  mov rdi, 1
  lea rsi, [rip + message]
  mov rdx, 14
  syscall
  mov rax, 60
  mov rdi, 47
  syscall
message:
  .ascii "artifact-link\n"
outdir:
  .asciz "out"
target:
  .asciz "blob.bin"
linkpath:
  .asciz "out/link"
ASM
cp "$out/artifact_success.bin" "$out/artifact_denied.bin"

python3 - <<'PY'
import io
import tarfile
from pathlib import Path

out = Path('ops/probes')
out.mkdir(parents=True, exist_ok=True)

def write_script_tar(name, source):
    data = source.encode()
    with tarfile.open(out / name, 'w', format=tarfile.USTAR_FORMAT) as tar:
        info = tarfile.TarInfo('test.js')
        info.size = len(data)
        info.mode = 0o644
        info.mtime = 0
        info.uid = 65534
        info.gid = 65534
        info.uname = ''
        info.gname = ''
        tar.addfile(info, io.BytesIO(data))

write_script_tar('runtime_success.tar', r'''
const fs = require('fs');
const versionOk = process.version === 'v22.12.0';
const argOk = process.argv[2] === 'runtime-arg';
const mounts = fs.readFileSync('/proc/mounts', 'utf8');
const rootReadOnly = /(?:\/dev\/vda|\/dev\/root)\s+\/\s+squashfs\s+ro/.test(mounts);
const tmpWritable = /\s+\/tmp\s+ext4\s+rw/.test(mounts);
const hadResidue = fs.existsSync('/work/residue.txt');
fs.writeFileSync('/work/residue.txt', 'descartavel\n');
fs.mkdirSync('/work/out', { recursive: true });
const ok = versionOk && argOk && rootReadOnly && tmpWritable && !hadResidue;
fs.writeFileSync('/work/out/runtime.txt', `${process.version}\n${process.argv[2] || ''}\nroot-ro=${rootReadOnly}\ntmp-rw=${tmpWritable}\nresidue=${hadResidue}\n`);
console.log(ok ? 'runtime-ok' : 'runtime-bad');
process.exitCode = ok ? 48 : 24;
''')

write_script_tar('runtime_browser.tar', r'''
const fs = require('fs');
const { chromium } = require('playwright-core');

(async () => {
  fs.mkdirSync('/work/out/video', { recursive: true });
  const browser = await chromium.launch({
    executablePath: '/opt/browser/chrome-headless-shell',
    headless: true,
    args: ['--no-sandbox', '--disable-setuid-sandbox', '--disable-dev-shm-usage']
  });
  const context = await browser.newContext({
    viewport: { width: 360, height: 240 },
    recordVideo: { dir: '/work/out/video', size: { width: 360, height: 240 } }
  });
  const page = await context.newPage();
  await page.setContent(`<!doctype html><html lang="pt-BR"><body style="font-family:sans-serif;background:#fff;color:#111"><button id="increment">Incrementar</button><output id="count">0</output><script>document.getElementById('increment').onclick=()=>{const out=document.getElementById('count');out.textContent=String(Number(out.textContent)+1)}</script></body></html>`);
  await page.click('#increment');
  const count = await page.textContent('#count');
  await page.waitForTimeout(450);
  await page.screenshot({ path: '/work/out/tela.png', fullPage: true });
  let networkBlocked = false;
  try {
    await page.goto('https://example.com/', { timeout: 1200, waitUntil: 'domcontentloaded' });
  } catch (_) {
    networkBlocked = true;
  }
  await context.close();
  await browser.close();
  const videos = fs.readdirSync('/work/out/video').filter((name) => name.endsWith('.webm'));
  if (videos.length === 1) {
    fs.renameSync(`/work/out/video/${videos[0]}`, '/work/out/video.webm');
  }
  const videoBytes = videos.length === 1 ? fs.statSync('/work/out/video.webm').size : 0;
  const assertions = {
    synthetic_offline_interaction: count === '1',
    network_blocked: networkBlocked,
    screenshot_png: fs.statSync('/work/out/tela.png').size > 1000,
    one_video: videos.length === 1,
    video_bytes: videoBytes,
    browser_version: '161.0.8219.4',
    playwright_version: '1.66.1'
  };
  fs.writeFileSync('/work/out/assertions.json', `${JSON.stringify(assertions, null, 2)}\n`);
  const ok = Object.values(assertions).every((value) => value !== false) && videoBytes > 1000;
  console.log(ok ? 'browser-ok' : 'browser-bad');
  process.exitCode = ok ? 50 : 31;
})().catch((error) => {
  try {
    fs.mkdirSync('/work/out', { recursive: true });
    fs.writeFileSync('/work/out/browser-error.txt', `${error && error.message ? error.message : error}\n`);
  } catch (_) {}
  console.error(error && error.message ? error.message : error);
  process.exitCode = 32;
});
''')
PY

python3 - <<'PYTAR'
import io
import tarfile
from pathlib import Path
out = Path('ops/probes')
out.mkdir(parents=True, exist_ok=True)
data = Path('scripts/fixtures/v29_offline.js').read_bytes()
with tarfile.open(out / 'v29_offline.tar', 'w', format=tarfile.USTAR_FORMAT) as tar:
    info = tarfile.TarInfo('test.js')
    info.size = len(data)
    info.mode = 0o644
    info.mtime = 0
    info.uid = 65534
    info.gid = 65534
    info.uname = ''
    info.gname = ''
    tar.addfile(info, io.BytesIO(data))
PYTAR

python3 - <<'PYPIPELINE'
import io
import tarfile
from pathlib import Path

out = Path('ops/probes')

def add_script(tar, name, source):
    data = source.encode()
    info = tarfile.TarInfo(name)
    info.size = len(data)
    info.mode = 0o644
    info.mtime = 0
    info.uid = 65534
    info.gid = 65534
    info.uname = ''
    info.gname = ''
    tar.addfile(info, io.BytesIO(data))

prepare = r'''
const fs = require('fs');
fs.writeFileSync('/work/pipeline-state.txt', 'prepared\n');
console.log('pipeline-prepare-ok');
'''

test = r'''
const fs = require('fs');
if (fs.readFileSync('/work/pipeline-state.txt', 'utf8') !== 'prepared\n') {
  console.error('pipeline-state-missing');
  process.exit(6);
}
fs.mkdirSync('/work/out', { recursive: true });
fs.writeFileSync('/work/out/intermediate.json', JSON.stringify({ prepared: true }));
console.log('pipeline-test-ok');
'''

report = r'''
const fs = require('fs');
const state = fs.readFileSync('/work/pipeline-state.txt', 'utf8');
const intermediate = JSON.parse(fs.readFileSync('/work/out/intermediate.json', 'utf8'));
fs.writeFileSync('/work/out/pipeline-report.json', JSON.stringify({ state, intermediate }));
console.log('pipeline-report-ok');
process.exitCode = 53;
'''

fail = r'''
console.log('pipeline-failing');
process.exit(7);
'''

never = r'''
const fs = require('fs');
fs.mkdirSync('/work/out', { recursive: true });
fs.writeFileSync('/work/out/never.txt', 'should-not-run\n');
console.log('pipeline-never-ran');
'''

with tarfile.open(out / 'runtime_pipeline.tar', 'w', format=tarfile.USTAR_FORMAT) as tar:
    add_script(tar, 'prepare.js', prepare)
    add_script(tar, 'test.js', test)
    add_script(tar, 'report.js', report)

with tarfile.open(out / 'runtime_pipeline_failure.tar', 'w', format=tarfile.USTAR_FORMAT) as tar:
    add_script(tar, 'prepare.js', prepare)
    add_script(tar, 'fail.js', fail)
    add_script(tar, 'never.js', never)

wait = r"""
setTimeout(() => console.log('pipeline-wait-ok'), 700);
"""

slow = r"""
setTimeout(() => console.log('pipeline-slow-finished'), 1200);
"""

after_timeout = r"""
const fs = require('fs');
fs.mkdirSync('/work/out', { recursive: true });
fs.writeFileSync('/work/out/after-timeout.txt', 'should-not-run\n');
console.log('pipeline-after-timeout-ran');
"""

with tarfile.open(out / 'runtime_pipeline_timeout.tar', 'w', format=tarfile.USTAR_FORMAT) as tar:
    add_script(tar, 'wait.js', wait)
    add_script(tar, 'slow.js', slow)
    add_script(tar, 'after.js', after_timeout)
PYPIPELINE
