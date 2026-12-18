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
