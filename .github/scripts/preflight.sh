#!/bin/bash
# Check one thing a release needs, before anything is built. It never prints a secret.
# usage: preflight.sh tag | branch | set NAME... | homebrew | mac-cert | notary | keystore NAME CERT_NAME
set -euo pipefail

fail() { echo "::error::$*" >&2; exit 1; }

need() { # need NAME...: each variable has a value
    local name missing=
    for name; do [ -n "${!name:-}" ] || missing+=" $name"; done
    [ -z "$missing" ] || fail "not set in the release environment:$missing"
}

decode() { printf %s "${!1}" | openssl base64 -d -A > "$work/$2"; }
url64() { openssl base64 -A | tr '+/' '-_' | tr -d =; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
umask 077
check=$1
shift
case $check in
tag)
    tag=$GITHUB_REF_NAME
    "$(dirname "$0")/release-notes.sh" "${tag#v}" > /dev/null
    version=${tag#v}
    branch=release-${version%%-*}
    on() { git rev-parse -q --verify "refs/remotes/origin/$1" > /dev/null && git merge-base --is-ancestor HEAD "refs/remotes/origin/$1"; }
    on main || on "$branch" ||
        fail "$tag is on neither main nor $branch. The mirror copies no branch but main, so push $branch to GitHub before its tag."
    published=$(gh release list --repo "$GITHUB_REPOSITORY" --exclude-drafts --limit 1000 --json tagName --jq '.[].tagName')
    ! grep -qxF -- "$tag" <<< "$published" || fail "$tag is already public"
    ;;
branch)
    # 0.0.0 stands for no version, as in Cargo.toml, so release-0.0.0 is only for rehearsals.
    version=${GITHUB_REF_NAME#release-}
    [ "$version" = 0.0.0 ] || "$(dirname "$0")/release-notes.sh" "$version" > /dev/null
    ;;
set)
    need "$@"
    ;;
homebrew)
    need HOMEBREW_TAP_TOKEN
    # GitHub refuses even a dry run without write access. The name after refs/heads is never created.
    # shellcheck disable=SC2016
    GIT_TERMINAL_PROMPT=0 git -c credential.helper= \
        -c credential.helper='!f() { echo username=x-access-token; echo "password=$HOMEBREW_TAP_TOKEN"; }; f' \
        push --dry-run "${TAP_URL:-https://github.com/irixfans/homebrew-origami}" HEAD:refs/heads/preflight ||
        fail "HOMEBREW_TAP_TOKEN cannot write to the tap"
    ;;
mac-cert)
    need MACOS_CERT_P12_BASE64 MACOS_CERT_PASSWORD APPLE_TEAM_ID
    decode MACOS_CERT_P12_BASE64 cert.p12
    # Keychain exports use ciphers that OpenSSL 3 calls legacy.
    openssl pkcs12 -legacy -in "$work/cert.p12" -clcerts -nokeys -passin env:MACOS_CERT_PASSWORD -out "$work/cert.pem" ||
        fail "the Mac certificate does not open"
    subject=$(openssl x509 -in "$work/cert.pem" -noout -subject)
    [[ $subject == *"Developer ID Application"*"($APPLE_TEAM_ID)"* ]] ||
        fail "the Mac certificate is not the team's Developer ID Application certificate"
    openssl x509 -in "$work/cert.pem" -noout -checkend 86400 > /dev/null ||
        fail "the Mac certificate expires within a day: $(openssl x509 -in "$work/cert.pem" -noout -enddate)"
    ;;
notary)
    need ASC_KEY_ID ASC_ISSUER_ID ASC_KEY_P8_BASE64
    decode ASC_KEY_P8_BASE64 key.p8
    now=$(date +%s)
    token=$(printf '{"alg":"ES256","kid":"%s","typ":"JWT"}' "$ASC_KEY_ID" | url64).$(
        printf '{"iss":"%s","iat":%d,"exp":%d,"aud":"appstoreconnect-v1"}' "$ASC_ISSUER_ID" "$now" $((now + 600)) | url64)
    # A token carries the signature's two numbers side by side, 32 bytes each, not openssl's DER.
    signature=$(printf %s "$token" | openssl dgst -sha256 -sign "$work/key.p8" | openssl asn1parse -inform DER |
        awk -F: '/INTEGER/ {printf "%64s", $4}' | tr ' ' 0)
    token=$token.$(printf %b "$(sed 's/../\\x&/g' <<< "$signature")" | url64)
    code=$(curl -sS --retry 3 -o "$work/reply" -w '%{http_code}' -H @- \
        https://appstoreconnect.apple.com/notary/v2/submissions <<< "Authorization: Bearer $token")
    [ "$code" = 200 ] || { cat "$work/reply" >&2; fail "Apple's notary service answered $code"; }
    ;;
keystore)
    need "$1_KEYSTORE_BASE64" "$1_KEYSTORE_PASSWORD" "$2"
    decode "$1_KEYSTORE_BASE64" keystore
    keytool -list -v -keystore "$work/keystore" -storepass:env "$1_KEYSTORE_PASSWORD" > "$work/list" ||
        { cat "$work/list" >&2; fail "the $1 keystore does not open"; }
    norm() { tr -d ': \t' | tr a-f A-F; }
    want=$(norm <<< "${!2}")
    [[ $(norm < "$work/list") == *"SHA256$want"* ]] || fail "the $1 keystore's certificate is not $2"
    ;;
*)
    fail "unknown check $check"
    ;;
esac
