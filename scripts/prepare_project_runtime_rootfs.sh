#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
output_rootfs="${1:-ops/firecracker/project-runtime.ext4}"
cache="ops/firecracker/project-runtime-cache"
mkdir -p "$cache" "$(dirname "$output_rootfs")"

download_verified() {
  local url="$1"
  local sha="$2"
  local file="$3"
  if [ ! -f "$file" ] || ! echo "$sha  $file" | sha256sum -c --quiet 2>/dev/null; then
    rm -f "$file"
    curl -fsSL --retry 2 --max-time 300 -o "$file" "$url"
  fi
  echo "$sha  $file" | sha256sum -c --quiet
}

node_version="22.12.0"
node_archive="$cache/node-v${node_version}-linux-x64.tar.xz"
browser_version="161.0.8219.4"
browser_archive="$cache/chrome-headless-shell-${browser_version}-linux64.zip"
playwright_version="1.66.1"
playwright_archive="$cache/playwright-core-${playwright_version}.tgz"
ffmpeg_revision="1013"
ffmpeg_archive="$cache/ffmpeg-linux-${ffmpeg_revision}.zip"
dejavu_version="2.37"
dejavu_archive="$cache/dejavu-fonts-ttf-${dejavu_version}.zip"

download_verified \
  "https://nodejs.org/dist/v${node_version}/node-v${node_version}-linux-x64.tar.xz" \
  "22982235e1b71fa8850f82edd09cdae7e3f32df1764a9ec298c72d25ef2c164f" \
  "$node_archive"
download_verified \
  "https://storage.googleapis.com/chrome-for-testing-public/${browser_version}/linux64/chrome-headless-shell-linux64.zip" \
  "5a72bbd73f9031eaca95a604d8e0c2a88286bf35109f2036928ca28c0152a430" \
  "$browser_archive"
download_verified \
  "https://registry.npmjs.org/playwright-core/-/playwright-core-${playwright_version}.tgz" \
  "278b23535e0c0047aba3e773dc6733320afcc029d045664ee56b6e0d272ec743" \
  "$playwright_archive"
download_verified \
  "https://cdn.playwright.dev/dbazure/download/playwright/builds/ffmpeg/${ffmpeg_revision}/ffmpeg-linux.zip" \
  "ee986434d158f74fb5d9c5ff1092026ceedb63f324fe90b5be89460926b7b679" \
  "$ffmpeg_archive"
download_verified \
  "https://github.com/dejavu-fonts/dejavu-fonts/releases/download/version_2_37/dejavu-fonts-ttf-${dejavu_version}.zip" \
  "7576310b219e04159d35ff61dd4a4ec4cdba4f35c00e002a136f00e96a908b0a" \
  "$dejavu_archive"

RUSTFLAGS='-C target-feature=+crt-static' cargo build -q --release -p fio-guest-project --target x86_64-unknown-linux-gnu
project_binary="target/x86_64-unknown-linux-gnu/release/fio-guest-project"
file "$project_binary" | grep -q 'static-pie linked\|statically linked' || {
  echo "binário convidado de projeto não está estaticamente ligado" >&2
  exit 1
}

assets="$(mktemp -d /tmp/fio-project-runtime-assets.XXXXXX)"
mount_dir="$(mktemp -d /tmp/fio-project-runtime-rootfs.XXXXXX)"
tmp_output="${output_rootfs}.tmp"
cleanup() {
  sudo -n umount "$mount_dir" >/dev/null 2>&1 || true
  rmdir "$mount_dir" >/dev/null 2>&1 || true
  rm -rf "$assets"
}
trap cleanup EXIT

mkdir -p "$assets/node" "$assets/playwright" "$assets/browser" "$assets/ffmpeg" "$assets/fonts"
tar -xJf "$node_archive" -C "$assets/node"
tar -xzf "$playwright_archive" -C "$assets/playwright"
unzip -q "$browser_archive" -d "$assets/browser"
unzip -q "$ffmpeg_archive" -d "$assets/ffmpeg"
unzip -q "$dejavu_archive" -d "$assets/fonts"

rm -f "$tmp_output"
truncate -s 512M "$tmp_output"
mkfs.ext4 -q -F "$tmp_output"
sudo -n mount -o loop "$tmp_output" "$mount_dir"

sudo -n cp "$project_binary" "$mount_dir/fio-project"
sudo -n mkdir -p \
  "$mount_dir/work" "$mount_dir/dev" "$mount_dir/proc" "$mount_dir/tmp" \
  "$mount_dir/opt/node/bin" \
  "$mount_dir/opt/playwright/node_modules" \
  "$mount_dir/opt/pw-browsers/ffmpeg-${ffmpeg_revision}"

sudo -n cp "$assets/node/node-v${node_version}-linux-x64/bin/node" "$mount_dir/opt/node/bin/node"
sudo -n cp "$assets/node/node-v${node_version}-linux-x64/LICENSE" "$mount_dir/opt/node/LICENSE"
sudo -n cp -a "$assets/browser/chrome-headless-shell-linux64" "$mount_dir/opt/browser"
sudo -n cp -a "$assets/playwright/package" "$mount_dir/opt/playwright/node_modules/playwright-core"
sudo -n cp "$assets/ffmpeg/ffmpeg-linux" "$mount_dir/opt/pw-browsers/ffmpeg-${ffmpeg_revision}/ffmpeg-linux"
sudo -n cp "$assets/ffmpeg/COPYING.LGPLv2.1" "$mount_dir/opt/pw-browsers/ffmpeg-${ffmpeg_revision}/COPYING.LGPLv2.1"

copy_deps() {
  local binary="$1"
  ldd "$binary" 2>/dev/null | awk '/=> \// { print $3 } /^\s*\// { print $1 }' | sort -u | while read -r lib; do
    case "$lib" in
      *linux-vdso*) continue ;;
    esac
    [ -f "$lib" ] || continue
    sudo -n cp --parents -L "$lib" "$mount_dir"
  done
}
copy_deps "$assets/node/node-v${node_version}-linux-x64/bin/node"
copy_deps "$assets/browser/chrome-headless-shell-linux64/chrome-headless-shell"

sudo -n mkdir -p "$mount_dir/etc/fonts" "$mount_dir/usr/share/fonts/truetype/dejavu"
sudo -n cp "$assets/fonts/dejavu-fonts-ttf-${dejavu_version}/ttf"/*.ttf "$mount_dir/usr/share/fonts/truetype/dejavu/"
sudo -n cp "$assets/fonts/dejavu-fonts-ttf-${dejavu_version}/LICENSE" "$mount_dir/usr/share/fonts/truetype/dejavu/LICENSE"
cat >"$assets/fonts.conf" <<'FONTCONFIG'
<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "fonts.dtd">
<fontconfig>
  <dir>/usr/share/fonts/truetype/dejavu</dir>
  <cachedir>/tmp</cachedir>
  <alias><family>sans-serif</family><prefer><family>DejaVu Sans</family></prefer></alias>
  <alias><family>serif</family><prefer><family>DejaVu Serif</family></prefer></alias>
  <alias><family>monospace</family><prefer><family>DejaVu Sans Mono</family></prefer></alias>
</fontconfig>
FONTCONFIG
sudo -n cp "$assets/fonts.conf" "$mount_dir/etc/fonts/fonts.conf"

echo 'root:x:0:0:root:/root:/bin/false
nobody:x:65534:65534:nobody:/tmp:/bin/false' | sudo -n tee "$mount_dir/passwd" >/dev/null
sudo -n mkdir -p "$mount_dir/etc"
sudo -n mv "$mount_dir/passwd" "$mount_dir/etc/passwd"

sudo -n chmod 0755 \
  "$mount_dir/fio-project" \
  "$mount_dir/opt/node/bin/node" \
  "$mount_dir/opt/browser/chrome-headless-shell" \
  "$mount_dir/opt/pw-browsers/ffmpeg-${ffmpeg_revision}/ffmpeg-linux"
sudo -n chown 65534:65534 "$mount_dir/work" "$mount_dir/tmp"
sudo -n chmod 0700 "$mount_dir/work"
sudo -n chmod 1777 "$mount_dir/tmp"
sync
sudo -n umount "$mount_dir"
rmdir "$mount_dir"
rm -rf "$assets"
trap - EXIT
mv "$tmp_output" "$output_rootfs"
chmod 0444 "$output_rootfs"
python3 - "$output_rootfs" <<'PYDIGEST'
import hashlib,json,os,sys
path=sys.argv[1]
st=os.stat(path)
hasher=hashlib.sha256()
with open(path,'rb') as source:
    for chunk in iter(lambda: source.read(1024*1024), b''):
        hasher.update(chunk)
digest=hasher.hexdigest()
meta={
 'schema':'fio-image-digest-cache-v1','sha256':digest,
 'device':st.st_dev,'inode':st.st_ino,'len':st.st_size,
 'mtime':int(st.st_mtime),'mtime_nsec':st.st_mtime_ns%1_000_000_000,
 }
tmp_path=path+'.sha256.tmp'
with open(tmp_path,'w') as out:
    json.dump(meta,out,separators=(',',':'))
    out.write('\n')
os.chmod(tmp_path,0o444)
os.replace(tmp_path,path+'.sha256')
print(digest,path)
PYDIGEST
sha256sum "$output_rootfs" "$project_binary"
printf 'node=%s\nplaywright-core=%s\nchrome-headless-shell=%s\nffmpeg-revision=%s\ndejavu-fonts=%s\n' \
  "$node_version" "$playwright_version" "$browser_version" "$ffmpeg_revision" "$dejavu_version"
