#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
assets_dir="${FIO_ASSETS_DIR:-ops/firecracker}"
mkdir -p "$assets_dir"
cd "$assets_dir"

firecracker_version="1.18.0"
firecracker_sha="b33f46cd6d88834cf6a4f8d184f08f219809c636236bffd286d233a60602a2ba"
jailer_sha="ddadbaa15b5c942271a83b7040ca7259c8ccf92a9e08d44cce0b86fa407ba460"
kernel_file="vmlinux-6.18.65"
kernel_sha="7f8ba4d0787cdd4167530c686a041943b999afc1157eaf558240541a679f1030"
rootfs_src="ubuntu-24.04.squashfs"
rootfs_sha="f05714c06597fa4faf9feda0d76579af81ef9ba0347dd638bd623c050b3430e9"
artifact_prefix="firecracker-ci/20261216-389b9d58e0cc-0/x86_64"
s3="https://s3.amazonaws.com/spec.ccfc.min"

download() {
  local url="$1" out="$2" sha="$3"
  if [[ ! -f "$out" ]] || ! printf '%s  %s\n' "$sha" "$out" | sha256sum -c --status -; then
    curl -fL --retry 3 -o "$out.tmp" "$url"
    mv "$out.tmp" "$out"
    printf '%s  %s\n' "$sha" "$out" | sha256sum -c --status -
  fi
}

if [[ ! -x firecracker || ! -x jailer ]]; then
  download \
    "https://github.com/firecracker-microvm/firecracker/releases/download/v${firecracker_version}/firecracker-v${firecracker_version}-x86_64.tgz" \
    "firecracker-v${firecracker_version}-x86_64.tgz" \
    "1ac8eec866dd5eea14efecf6323e22b23eea24054545338a5b34bc5bca6623cd"
  tar xzf "firecracker-v${firecracker_version}-x86_64.tgz" \
    "release-v${firecracker_version}-x86_64/firecracker-v${firecracker_version}-x86_64" \
    "release-v${firecracker_version}-x86_64/jailer-v${firecracker_version}-x86_64"
  mv "release-v${firecracker_version}-x86_64/firecracker-v${firecracker_version}-x86_64" firecracker
  mv "release-v${firecracker_version}-x86_64/jailer-v${firecracker_version}-x86_64" jailer
  chmod +x firecracker jailer
  rm -rf "release-v${firecracker_version}-x86_64"
fi
printf '%s  %s\n' "$firecracker_sha" firecracker | sha256sum -c --status -
printf '%s  %s\n' "$jailer_sha" jailer | sha256sum -c --status -

download "$s3/$artifact_prefix/$kernel_file" "$kernel_file" "$kernel_sha"
download "$s3/$artifact_prefix/$rootfs_src" "$rootfs_src" "$rootfs_sha"

if [[ ! -f ubuntu-24.04.ext4 ]]; then
  if [[ -d squashfs-root ]] && [[ "$(id -u)" -ne 0 ]] && sudo -n true 2>/dev/null; then
    sudo rm -rf squashfs-root
  else
    rm -rf squashfs-root
  fi
  rm -f ubuntu-24.04.ext4
  unsquashfs -q -d squashfs-root "$rootfs_src"
  if [[ "$(id -u)" -eq 0 ]]; then
    chown -R root:root squashfs-root
  elif sudo -n true 2>/dev/null; then
    sudo chown -R root:root squashfs-root
  else
    echo "aviso: sem sudo não interativo; arquivos da rootfs podem não pertencer a root" >&2
  fi
  truncate -s 768M ubuntu-24.04.ext4
  if [[ "$(id -u)" -eq 0 ]]; then
    mkfs.ext4 -q -d squashfs-root -F ubuntu-24.04.ext4
  elif sudo -n true 2>/dev/null; then
    sudo mkfs.ext4 -q -d squashfs-root -F ubuntu-24.04.ext4
    sudo chown "$(id -u):$(id -g)" ubuntu-24.04.ext4
  else
    mkfs.ext4 -q -d squashfs-root -F ubuntu-24.04.ext4
  fi
fi

echo "assets_prontos=$(pwd)"
echo "firecracker=$(./firecracker --version | head -1)"
echo "jailer=$(./jailer --version | head -1)"
