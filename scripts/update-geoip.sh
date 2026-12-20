#!/usr/bin/env bash
# Download the free DB-IP "IP to City Lite" and "IP to ASN Lite" databases (CC BY 4.0, monthly,
# no account) into data/geoip/ for the backend's local lookups: visitor locations, and hosting
# networks whose browser traffic is likely automated. Visitor IPs never leave the server.
#
# Idempotent: does nothing when this month's file is already installed. Early in a month,
# before DB-IP publishes the new release, it falls back to the previous month.
# Restart the backend afterwards to load a new file (make geoip does this).
#
# Attribution required by the licence: "IP Geolocation by DB-IP" linking to https://db-ip.com
set -Eeuo pipefail
umask 022

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dir="${GEOIP_DIR:-$repo_root/data/geoip}"
target="$dir/dbip-city-lite.mmdb"
version_file="$dir/VERSION"

die() { printf '%s\n' "$*" >&2; exit 1; }
command -v curl >/dev/null || die 'curl is required.'
command -v gzip >/dev/null || die 'gzip is required.'
mkdir -p "$dir"

month_offset() {
  # GNU date and BSD/macOS date spell relative months differently.
  date -u -d "$(date -u +%Y-%m-01) -$1 month" +%Y-%m 2>/dev/null || date -u -v-"$1"m +%Y-%m
}

# install <DB-IP edition> <target file> <version file>: download this month's (or last month's)
# release unless it is already installed. Returns 1 if nothing could be installed.
install() {
  local edition="$1" target="$2" version_file="$3" installed month url
  installed="$(cat "$version_file" 2>/dev/null || true)"
  for offset in 0 1; do
    month="$(month_offset "$offset")"
    if [[ "$installed" == "$month" && -s "$target" ]]; then
      printf 'DB-IP %s is current (%s).\n' "$edition" "$month"
      return 0
    fi
    url="https://download.db-ip.com/free/dbip-$edition-$month.mmdb.gz"
    tmp="$(mktemp "$dir/.download.XXXXXX")" || { printf 'Could not create a temporary file in %s\n' "$dir" >&2; return 1; }
    trap 'rm -f "$tmp" "$tmp.mmdb"' EXIT
    printf 'Downloading DB-IP %s %s…\n' "$edition" "$month"
    if ! curl --fail --silent --show-error --location --retry 3 --max-time 600 -o "$tmp" "$url"; then
      rm -f "$tmp"
      printf 'Not available yet: %s\n' "$url" >&2
      continue
    fi
    # Called from `install … ||`, where errexit is off: check every step explicitly so a failed
    # one keeps the existing database and reports failure.
    if ! gzip -dc "$tmp" > "$tmp.mmdb"; then
      rm -f "$tmp" "$tmp.mmdb"
      printf 'Could not decompress %s\n' "$url" >&2
      return 1
    fi
    # Every MaxMind-format database ends with this metadata marker; reject anything else.
    if ! tail -c 131072 "$tmp.mmdb" | LC_ALL=C grep -aq $'\xab\xcd\xefMaxMind.com'; then
      rm -f "$tmp" "$tmp.mmdb"
      printf 'Downloaded file is not a valid MMDB database: %s\n' "$url" >&2
      return 1
    fi
    # Write the version first, so a failure leaves the old database and version together.
    if ! { chmod 644 "$tmp.mmdb" && printf '%s\n' "$month" > "$version_file.tmp" \
      && mv -f "$tmp.mmdb" "$target" && mv -f "$version_file.tmp" "$version_file"; }; then
      rm -f "$tmp" "$tmp.mmdb" "$version_file.tmp"
      printf 'Could not install %s\n' "$target" >&2
      return 1
    fi
    rm -f "$tmp"
    printf 'Installed %s (%s).\n' "$target" "$(du -h "$target" | cut -f1)"
    return 0
  done
  if [[ -s "$target" ]]; then
    printf 'Download failed; keeping the existing %s (%s).\n' "$target" "${installed:-unknown version}" >&2
    return 0
  fi
  return 1
}

install city-lite "$target" "$version_file" || die 'Could not download a DB-IP City Lite database.'
# The ASN database only enables hosting-network detection, so a failure is not fatal.
install asn-lite "$dir/dbip-asn-lite.mmdb" "$dir/VERSION-asn" \
  || printf 'Could not download DB-IP ASN Lite; hosting networks will not be recognised.\n' >&2
