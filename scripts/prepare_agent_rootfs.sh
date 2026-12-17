#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
output_rootfs="${1:-ops/firecracker/agent-runtime.ext4}"
RUSTFLAGS='-C target-feature=+crt-static' cargo build -q --release -p fio-guest-agent -p fio-guest-project --target x86_64-unknown-linux-gnu

agent_binary="target/x86_64-unknown-linux-gnu/release/fio-guest-agent"
project_binary="target/x86_64-unknown-linux-gnu/release/fio-guest-project"
for binary in "$agent_binary" "$project_binary"; do
  file "$binary" | grep -q 'static-pie linked\|statically linked' || {
    echo "binário convidado não está estaticamente ligado: $binary" >&2
    file "$binary" >&2
    exit 1
  }
done

tmp_output="${output_rootfs}.tmp"
rm -f "$tmp_output"
truncate -s 32M "$tmp_output"
mkfs.ext4 -q -F "$tmp_output"
mount_dir="$(mktemp -d /tmp/fio-agent-rootfs.XXXXXX)"
cleanup() {
  sudo -n umount "$mount_dir" >/dev/null 2>&1 || true
  rmdir "$mount_dir" >/dev/null 2>&1 || true
}
trap cleanup EXIT
sudo -n mount -o loop "$tmp_output" "$mount_dir"
sudo -n cp "$agent_binary" "$mount_dir/fio-agent"
sudo -n cp "$project_binary" "$mount_dir/fio-project"
sudo -n mkdir -p "$mount_dir/work" "$mount_dir/dev" "$mount_dir/proc" "$mount_dir/tmp"
sudo -n chmod 0755 "$mount_dir/fio-agent" "$mount_dir/fio-project"
sudo -n chown 65534:65534 "$mount_dir/work" "$mount_dir/tmp"
sudo -n chmod 0700 "$mount_dir/work"
sudo -n chmod 1777 "$mount_dir/tmp"
sync
sudo -n umount "$mount_dir"
rmdir "$mount_dir"
trap - EXIT
mv "$tmp_output" "$output_rootfs"
sha256sum "$output_rootfs" "$agent_binary" "$project_binary"
