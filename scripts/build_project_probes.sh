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

sha256sum "$out"/*.bin
