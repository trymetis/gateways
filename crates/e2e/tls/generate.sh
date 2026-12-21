#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

days=36500

if [[ ! -f ca.key ]]; then
  openssl ecparam -name prime256v1 -genkey -noout | openssl pkcs8 -topk8 -nocrypt -out ca.key
  openssl req -x509 -new -key ca.key -sha256 -days "$days" -subj "/CN=Metis gateways e2e CA" \
    -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign" \
    -out ca.crt
fi

issue() {
  local name="$1" sans="$2"
  mkdir -p "$name"
  openssl ecparam -name prime256v1 -genkey -noout | openssl pkcs8 -topk8 -nocrypt -out "$name/cert.key"
  openssl req -new -key "$name/cert.key" -subj "/CN=${sans%%,*}" -out "$work/req.csr"
  printf 'basicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\nsubjectAltName=%s\n' \
    "$(printf '%s' "$sans" | sed 's/\([^,]*\)/DNS:\1/g')" >"$work/ext.cnf"
  openssl x509 -req -in "$work/req.csr" -CA ca.crt -CAkey ca.key -CAcreateserial \
    -CAserial "$work/ca.srl" -sha256 -days "$days" -extfile "$work/ext.cnf" -out "$name/cert.crt"
}

issue receiver hooks.kilnworks.test
