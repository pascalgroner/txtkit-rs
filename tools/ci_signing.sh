#!/bin/bash
# macOS signing on a GitHub runner, from the variable and secrets in docs/RELEASING.md.
#   ci_signing.sh check   tries the certificate and the Apple login, keeps nothing (run before the build)
#   ci_signing.sh setup   leaves the signing keychain and its settings for the next steps (run after the build)
# The key is not on the runner while the build runs code of other packages.
set -euo pipefail
mode=${1:-}
case "$mode" in check | setup) ;; *) echo "usage: ci_signing.sh check|setup"; exit 2 ;; esac

fail() { echo "::error::$1 (docs/RELEASING.md)"; exit 1; }

missing=""
for name in MACOS_SIGN_IDENTITY MACOS_CERTIFICATE_P12 MACOS_CERTIFICATE_PASSWORD APPLE_ID APPLE_APP_PASSWORD; do
  [ -n "${!name:-}" ] || missing="$missing $name"
done
[ -z "$missing" ] || fail "missing or empty:$missing"

keychain="$RUNNER_TEMP/signing.keychain-db"
certificate="$RUNNER_TEMP/certificate.p12"
profile=ci-notary
cleanup() {
  code=$?
  rm -f "$certificate"
  if [ "$mode" = check ] || [ "$code" -ne 0 ]; then
    security delete-keychain "$keychain" 2> /dev/null || true
  fi
}
trap cleanup EXIT

printf '%s' "$MACOS_CERTIFICATE_P12" | base64 --decode > "$certificate" 2> /dev/null && [ -s "$certificate" ] \
  || fail "MACOS_CERTIFICATE_P12 is not a base64 encoded .p12 file"

keychain_password=$(openssl rand -hex 24)
security create-keychain -p "$keychain_password" "$keychain"
security set-keychain-settings -lut 3600 "$keychain"
security unlock-keychain -p "$keychain_password" "$keychain"
security import "$certificate" -k "$keychain" -P "$MACOS_CERTIFICATE_PASSWORD" -T /usr/bin/codesign > /dev/null \
  || fail "MACOS_CERTIFICATE_PASSWORD does not open MACOS_CERTIFICATE_P12, or the file is damaged"
identities=$(security find-identity -p codesigning "$keychain")
[[ "$identities" == *"\"$MACOS_SIGN_IDENTITY\""* ]] \
  || fail "MACOS_CERTIFICATE_P12 does not hold the certificate and key named in MACOS_SIGN_IDENTITY"

team=${MACOS_SIGN_IDENTITY##*\(}
xcrun notarytool store-credentials "$profile" --apple-id "$APPLE_ID" --password "$APPLE_APP_PASSWORD" \
  --team-id "${team%\)}" --keychain "$keychain" \
  || fail "Apple refused the login: check APPLE_ID, APPLE_APP_PASSWORD (app-specific, same account) and the team id"

if [ "$mode" = check ]; then
  echo "certificate and Apple login ok"
  exit 0
fi
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$keychain_password" "$keychain" > /dev/null
security list-keychains -d user -s "$keychain" $(security list-keychains -d user | tr -d '"')
{
  echo "MACOS_SIGN_IDENTITY=$MACOS_SIGN_IDENTITY"
  echo "MACOS_NOTARY_PROFILE=$profile"
  echo "MACOS_NOTARY_KEYCHAIN=$keychain"
} >> "$GITHUB_ENV"
