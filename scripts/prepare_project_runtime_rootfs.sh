#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
umask 022

cd "$(dirname "$0")/.."
output_rootfs="${1:-ops/firecracker/project-runtime.squashfs}"
cache="$(pwd)/ops/firecracker/project-runtime-cache"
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

catalog_field() {
  python3 - "$1" "$2" <<'PY_CATALOG'
import json
import sys

with open('scripts/project-runtime-dependencies.json', encoding='utf-8') as source:
    catalog = json.load(source)
name, field = sys.argv[1], sys.argv[2]
for dependency in catalog['dependencies']:
    if dependency['name'] == name:
        print(dependency[field])
        break
else:
    raise SystemExit(f'dependência de runtime ausente do catálogo: {name}')
PY_CATALOG
}

node_version="$(catalog_field node version)"
node_url="$(catalog_field node origin)"
node_sha="$(catalog_field node sha256)"
node_archive="$cache/node-v${node_version}-linux-x64.tar.xz"
browser_version="$(catalog_field chrome-headless-shell version)"
browser_url="$(catalog_field chrome-headless-shell origin)"
browser_sha="$(catalog_field chrome-headless-shell sha256)"
browser_archive="$cache/chrome-headless-shell-${browser_version}-linux64.zip"
playwright_version="$(catalog_field playwright-core version)"
playwright_url="$(catalog_field playwright-core origin)"
playwright_sha="$(catalog_field playwright-core sha256)"
playwright_archive="$cache/playwright-core-${playwright_version}.tgz"
ffmpeg_revision="$(catalog_field ffmpeg version)"
ffmpeg_url="$(catalog_field ffmpeg origin)"
ffmpeg_sha="$(catalog_field ffmpeg sha256)"
ffmpeg_archive="$cache/ffmpeg-linux-${ffmpeg_revision}.zip"
dejavu_version="$(catalog_field dejavu-fonts version)"
dejavu_url="$(catalog_field dejavu-fonts origin)"
dejavu_sha="$(catalog_field dejavu-fonts sha256)"
dejavu_archive="$cache/dejavu-fonts-ttf-${dejavu_version}.zip"

download_verified "$node_url" "$node_sha" "$node_archive"
download_verified "$browser_url" "$browser_sha" "$browser_archive"
download_verified "$playwright_url" "$playwright_sha" "$playwright_archive"
download_verified "$ffmpeg_url" "$ffmpeg_sha" "$ffmpeg_archive"
download_verified "$dejavu_url" "$dejavu_sha" "$dejavu_archive"

system_packages_manifest="scripts/project-runtime-system-packages.tsv"
ubuntu_snapshot="20261218T000000Z"
deb_cache="$cache/system-debs"
apt_root="$cache/ubuntu-apt-${ubuntu_snapshot}"
apt_sources="$apt_root/sources.list"
mkdir -p "$deb_cache" "$apt_root/state/lists/partial" "$apt_root/cache/archives/partial"

system_package_rows() {
  grep -v '^#' "$system_packages_manifest"
}

system_deb_valid() {
  local file="$1"
  local sha="$2"
  local bytes="$3"
  [ -f "$deb_cache/$file" ] || return 1
  [ "$(sha256sum "$deb_cache/$file" | awk '{print $1}')" == "$sha" ] || return 1
  [ "$(stat -c%s "$deb_cache/$file")" == "$bytes" ]
}

needs_system_download=0
while IFS=$'\t' read -r _package _version file sha bytes; do
  [ -n "${file:-}" ] || continue
  if ! system_deb_valid "$file" "$sha" "$bytes"; then
    needs_system_download=1
    break
  fi
done < <(system_package_rows)

if [ "$needs_system_download" == 1 ]; then
  [ -f /usr/share/keyrings/ubuntu-archive-keyring.gpg ] || {
    echo "keyring oficial do Ubuntu ausente para validar o snapshot" >&2
    exit 1
  }
  cat >"$apt_sources" <<EOF_SOURCES
deb [signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg] https://snapshot.ubuntu.com/ubuntu/${ubuntu_snapshot} jammy main universe
deb [signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg] https://snapshot.ubuntu.com/ubuntu/${ubuntu_snapshot} jammy-updates main universe
deb [signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg] https://snapshot.ubuntu.com/ubuntu/${ubuntu_snapshot} jammy-security main universe
EOF_SOURCES
  apt_opts=(
    -o "Dir::Etc::sourcelist=$apt_sources"
    -o "Dir::Etc::sourceparts=-"
    -o "APT::Get::List-Cleanup=0"
    -o "Dir::State=$apt_root/state"
    -o "Dir::Cache=$apt_root/cache"
  )
  apt-get "${apt_opts[@]}" update
  while IFS=$'\t' read -r package version file sha bytes; do
    [ -n "${file:-}" ] || continue
    if system_deb_valid "$file" "$sha" "$bytes"; then
      continue
    fi
    rm -f "$deb_cache/$file"
    (cd "$deb_cache" && apt-get "${apt_opts[@]}" download "$package=$version")
  done < <(system_package_rows)
fi

while IFS=$'\t' read -r package version file sha bytes; do
  [ -n "${file:-}" ] || continue
  if ! system_deb_valid "$file" "$sha" "$bytes"; then
    echo "pacote de sistema divergente ou ausente: $package $version" >&2
    exit 1
  fi
done < <(system_package_rows)

python3 scripts/check_project_runtime_dependency_closure.py "$system_packages_manifest" "$deb_cache"

RUSTFLAGS='-C target-feature=+crt-static' cargo build -q --release -p fio-guest-project --target x86_64-unknown-linux-gnu
project_binary="target/x86_64-unknown-linux-gnu/release/fio-guest-project"
file "$project_binary" | grep -q 'static-pie linked\|statically linked' || {
  echo "binário convidado de projeto não está estaticamente ligado" >&2
  exit 1
}

assets="$(mktemp -d /tmp/fio-project-runtime-assets.XXXXXX)"
mount_dir="$(mktemp -d /tmp/fio-project-runtime-rootfs.XXXXXX)"
tmp_ext4="${output_rootfs}.ext4.tmp"
tmp_output="${output_rootfs}.tmp"
cleanup() {
  sudo -n umount "$mount_dir" >/dev/null 2>&1 || true
  rmdir "$mount_dir" >/dev/null 2>&1 || true
  rm -rf "$assets"
  rm -f "$tmp_ext4" "$tmp_output" "${tmp_output}.runtime-manifest.json"
}
trap cleanup EXIT

mkdir -p "$assets/node" "$assets/playwright" "$assets/browser" "$assets/ffmpeg" "$assets/fonts" "$assets/system"
tar -xJf "$node_archive" -C "$assets/node"
tar -xzf "$playwright_archive" -C "$assets/playwright"
unzip -q "$browser_archive" -d "$assets/browser"
unzip -q "$ffmpeg_archive" -d "$assets/ffmpeg"
unzip -q "$dejavu_archive" -d "$assets/fonts"
while IFS=$'\t' read -r _package _version file _sha _bytes; do
  [ -n "${file:-}" ] || continue
  dpkg-deb -x "$deb_cache/$file" "$assets/system"
done < <(system_package_rows)

rm -f "$tmp_ext4" "$tmp_output"
truncate -s 768M "$tmp_ext4"
mkfs.ext4 -q -F "$tmp_ext4"
sudo -n mount -o loop "$tmp_ext4" "$mount_dir"

sudo -n cp "$project_binary" "$mount_dir/fio-project"
sudo -n mkdir -p \
  "$mount_dir/work" "$mount_dir/dev" "$mount_dir/proc" "$mount_dir/tmp" \
  "$mount_dir/opt/node/bin" \
  "$mount_dir/opt/playwright/node_modules" \
  "$mount_dir/opt/pw-browsers/ffmpeg-${ffmpeg_revision}"

sudo -n cp "$assets/node/node-v${node_version}-linux-x64/bin/node" "$mount_dir/opt/node/bin/node"
sudo -n cp "$assets/node/node-v${node_version}-linux-x64/LICENSE" "$mount_dir/opt/node/LICENSE"
sudo -n cp -a --no-preserve=ownership "$assets/browser/chrome-headless-shell-linux64" "$mount_dir/opt/browser"
sudo -n cp -a --no-preserve=ownership "$assets/playwright/package" "$mount_dir/opt/playwright/node_modules/playwright-core"
sudo -n cp "$assets/ffmpeg/ffmpeg-linux" "$mount_dir/opt/pw-browsers/ffmpeg-${ffmpeg_revision}/ffmpeg-linux"
sudo -n cp "$assets/ffmpeg/COPYING.LGPLv2.1" "$mount_dir/opt/pw-browsers/ffmpeg-${ffmpeg_revision}/COPYING.LGPLv2.1"

resolve_system_path() {
  local path="$1"
  local target
  while [ -L "$path" ]; do
    target="$(readlink "$path")"
    if [[ "$target" == /* ]]; then
      path="$assets/system$target"
      if [ ! -e "$path" ] && [[ "$target" == /lib/* ]]; then
        path="$assets/system/usr$target"
      fi
    else
      path="$(dirname "$path")/$target"
    fi
  done
  [ -f "$path" ] && printf '%s' "$path"
}

copy_deps() {
  local binary="$1"
  ldd "$binary" 2>/dev/null | awk '/=> \// { print $3 } /^\s*\// { print $1 }' | sort -u | while read -r lib; do
    case "$lib" in
      *linux-vdso*) continue ;;
    esac
    rel="${lib#/}"
    source=""
    for candidate in "$assets/system/$rel" "$assets/system/usr/$rel"; do
      resolved="$(resolve_system_path "$candidate" || true)"
      if [ -n "$resolved" ]; then
        source="$resolved"
        break
      fi
    done
    if [ -z "$source" ]; then
      echo "biblioteca de sistema não encontrada no snapshot autorizado: $lib" >&2
      exit 1
    fi
    sudo -n mkdir -p "$mount_dir$(dirname "$lib")"
    sudo -n cp "$source" "$mount_dir$lib"
  done
}
copy_deps "$assets/node/node-v${node_version}-linux-x64/bin/node"
copy_deps "$assets/browser/chrome-headless-shell-linux64/chrome-headless-shell"

sudo -n mkdir -p "$mount_dir/lib/x86_64-linux-gnu" "$mount_dir/usr/lib"
sudo -n ln -s ../../lib/x86_64-linux-gnu "$mount_dir/usr/lib/x86_64-linux-gnu"
for system_lib_root in \
  "$assets/system/lib/x86_64-linux-gnu" \
  "$assets/system/usr/lib/x86_64-linux-gnu"; do
  if [ -d "$system_lib_root" ]; then
    sudo -n cp -a --no-preserve=ownership "$system_lib_root/." "$mount_dir/lib/x86_64-linux-gnu/"
  fi
done
for runtime_data in X11 alsa glib-2.0 libdrm; do
  if [ -d "$assets/system/usr/share/$runtime_data" ]; then
    sudo -n mkdir -p "$mount_dir/usr/share"
    sudo -n cp -a --no-preserve=ownership "$assets/system/usr/share/$runtime_data" "$mount_dir/usr/share/"
  fi
done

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

system_manifest_sha="$(sha256sum "$system_packages_manifest" | awk '{print $1}')"
cat >"$assets/runtime-manifest.json" <<EOF_MANIFEST
{
  "schema": "fio-project-runtime-manifest-v1",
  "ubuntu_snapshot": "$ubuntu_snapshot",
  "system_package_manifest_sha256": "$system_manifest_sha",
  "node": "$node_version",
  "playwright_core": "$playwright_version",
  "chrome_headless_shell": "$browser_version",
  "ffmpeg_revision": "$ffmpeg_revision",
  "dejavu_fonts": "$dejavu_version"
}
EOF_MANIFEST
sudo -n mkdir -p "$mount_dir/opt/fio/licenses/system"
sudo -n cp "$system_packages_manifest" "$mount_dir/opt/fio/system-packages.tsv"
sudo -n cp "$assets/runtime-manifest.json" "$mount_dir/opt/fio/runtime-manifest.json"
while IFS=$'\t' read -r package _version _file _sha _bytes; do
  [ -n "${package:-}" ] || continue
  copyright="$assets/system/usr/share/doc/$package/copyright"
  if [ ! -f "$copyright" ] && [ -L "$assets/system/usr/share/doc/$package" ]; then
    doc_target="$(readlink "$assets/system/usr/share/doc/$package")"
    copyright="$assets/system/usr/share/doc/$doc_target/copyright"
  fi
  if [ ! -f "$copyright" ]; then
    echo "copyright de pacote de sistema ausente: $package" >&2
    exit 1
  fi
  sudo -n cp "$copyright" "$mount_dir/opt/fio/licenses/system/$package.copyright"
done < <(system_package_rows)

sudo -n chmod 0755 \
  "$mount_dir/fio-project" \
  "$mount_dir/opt/node/bin/node" \
  "$mount_dir/opt/browser/chrome-headless-shell" \
  "$mount_dir/opt/pw-browsers/ffmpeg-${ffmpeg_revision}/ffmpeg-linux"
sudo -n chown 65534:65534 "$mount_dir/work" "$mount_dir/tmp"
sudo -n chmod 0700 "$mount_dir/work"
sudo -n chmod 1777 "$mount_dir/tmp"
sudo -n rm -rf "$mount_dir/lost+found"
sync
sudo -n mksquashfs "$mount_dir" "$tmp_output" \
  -noappend -comp zstd -all-time 0 -mkfs-time 0 -no-xattrs -no-progress >/dev/null
sudo -n chown "$(id -u):$(id -g)" "$tmp_output"
[ "$(dd if="$tmp_output" bs=4 count=1 2>/dev/null)" == "hsqs" ] || {
  echo "imagem de runtime não é squashfs válida" >&2
  exit 1
}
sudo -n umount "$mount_dir"
rmdir "$mount_dir"
rm -f "$tmp_ext4"
cp "$assets/runtime-manifest.json" "${tmp_output}.runtime-manifest.json"
rm -rf "$assets"
trap - EXIT
mv "$tmp_output" "$output_rootfs"
mv "${tmp_output}.runtime-manifest.json" "${output_rootfs}.runtime-manifest.json"
chmod 0444 "$output_rootfs" "${output_rootfs}.runtime-manifest.json"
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
printf 'node=%s\nplaywright-core=%s\nchrome-headless-shell=%s\nffmpeg-revision=%s\ndejavu-fonts=%s\nubuntu-snapshot=%s\nsystem-packages=%s\n' \
  "$node_version" "$playwright_version" "$browser_version" "$ffmpeg_revision" "$dejavu_version" \
  "$ubuntu_snapshot" "$(system_package_rows | wc -l)"
