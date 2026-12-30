#!/usr/bin/env bash
# Makes the certificates that tests/chains.rs shows to the engine: chains with one fault each, from the leaf upwards. Needs openssl 3.4. All of it is
# made up: nobody trusts root.der, and the keys, which are here for everybody to see, are worth nothing.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rm -f ./*.der ./*.key
from=20260101000000Z to=20360101000000Z
ec() { openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:"${2:-P-256}" -out "$work/$1.pem"; }
rsa() { openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:"$2" -out "$work/$1.pem"; }
ca='basicConstraints=critical,CA:TRUE
keyUsage=critical,keyCertSign,cRLSign'
# 10.0.2.2 is this computer for a Beam in QEMU, where nobody knows a.example.
leaf='basicConstraints=critical,CA:FALSE
extendedKeyUsage=serverAuth
subjectAltName=DNS:a.example,DNS:*.w.example,IP:192.0.2.7,IP:10.0.2.2'
# NAME ISSUER EXTENSIONS [more options]: a certificate for $work/NAME.pem, from $work/ISSUER.*
sign() {
    name=$1 issuer=$2 ext=$3
    shift 3
    openssl req -new -key "$work/${key:-$name}.pem" -subj "/CN=${cn:-$name}" -out "$work/r"
    printf '%s\n' "$ext" > "$work/e"
    openssl x509 -req -in "$work/r" -CA "$work/$issuer.crt" -CAkey "$work/${by:-$issuer}.pem" -extfile "$work/e" -not_before "${after:-$from}" -not_after "${before:-$to}" -out "$work/$name.crt" "${@:--sha256}"
}
root() {
    printf '[req]\ndistinguished_name=d\n[d]\n[e]\n%s\n' "$2" > "$work/c"
    openssl req -x509 -key "$work/$1.pem" -config "$work/c" -extensions e -subj "/CN=$1" -not_before $from -not_after $to -out "$work/$1.crt"
}
# FILE CERTIFICATE...: each with its length in front, two bytes.
chain() {
    out=$1.der
    shift
    : > "$out"
    for c; do
        openssl x509 -in "$work/$c.crt" -outform DER -out "$work/d"
        n=$(stat -c %s "$work/d")
        printf "\\$(printf %o $((n >> 8)))\\$(printf %o $((n & 255)))" >> "$out"
        cat "$work/d" >> "$out"
    done
}
for k in root stranger middle second plain leaf other; do ec $k; done
ec big P-384
rsa rsaca 2048
rsa rsaleaf 2048
rsa small 1024
root root "$ca"
root stranger "$ca"
root leaf "$leaf"
chain self_signed leaf
sign middle root "$ca"
sign leaf middle "$leaf"
chain root root
chain good leaf middle
chain no_middle leaf
chain more_than_needed leaf stranger middle root
sign big root "$ca"
key=leaf sign under_big big "$leaf" -sha384
chain good_p384 under_big big
sign rsaca root "$ca"
sign rsaleaf rsaca "$leaf"
chain good_rsa rsaleaf rsaca
after=20250101000000Z before=20260601000000Z key=leaf sign expired middle "$leaf"
chain expired expired middle
after=20300101000000Z key=leaf sign future middle "$leaf"
chain future future middle
key=second before=20260601000000Z sign old_middle root "$ca"
by=second key=leaf sign under_old old_middle "$leaf"
chain expired_middle under_old old_middle
key=leaf sign from_stranger stranger "$leaf"
chain stranger from_stranger stranger
key=leaf cn=a.example sign no_names middle 'basicConstraints=critical,CA:FALSE'
chain only_common_name no_names middle
key=leaf sign client middle "$(echo "$leaf" | sed s/serverAuth/clientAuth/)"
chain for_clients client middle
# Whoever has any certificate signs one for another name.
key=plain sign no_ca root 'basicConstraints=critical,CA:FALSE'
by=plain key=leaf sign under_no_ca no_ca "$leaf"
chain not_a_ca under_no_ca no_ca
key=plain sign silent root 'keyUsage=digitalSignature'
by=plain key=leaf sign under_silent silent "$leaf"
chain says_nothing_of_ca under_silent silent
key=second sign short root 'basicConstraints=critical,CA:TRUE,pathlen:0'
key=plain by=second sign below short "$ca"
by=plain key=leaf sign under_below below "$leaf"
chain too_deep under_below below short
key=second sign only_b root "$ca
nameConstraints=critical,permitted;DNS:b.example"
by=second key=leaf sign under_only_b only_b "$leaf"
chain name_not_allowed under_only_b only_b
key=second sign not_a root "$ca
nameConstraints=critical,excluded;DNS:a.example"
by=second key=leaf sign under_not_a not_a "$leaf"
chain name_forbidden under_not_a not_a
key=second sign clients_only root "$ca
extendedKeyUsage=clientAuth"
by=second key=leaf sign under_clients clients_only "$leaf"
chain ca_for_clients under_clients clients_only
key=leaf sign strange middle "$leaf
1.2.3.4=critical,ASN1:NULL"
chain strange_demand strange middle
key=leaf sign is_ca middle "$ca
subjectAltName=DNS:a.example"
chain ca_as_server is_ca middle
key=leaf sign sha1 rsaca "$leaf" -sha1
chain sha1 sha1 rsaca
key=small sign small_leaf middle "$leaf"
chain rsa1024 small_leaf middle
key=small sign small_ca root "$ca"
by=small key=leaf sign under_small small_ca "$leaf"
chain rsa1024_ca under_small small_ca
last=root lastkey=root list=
for n in 1 2 3 4 5 6 7 8; do
    ec "c$n"
    by=$lastkey sign "c$n" $last "$ca"
    last=c$n lastkey=c$n list="c$n $list"
done
key=leaf sign end c8 "$leaf"
chain too_long end $list
# One bit of the signature is another one: the last byte of the leaf.
cp "$work/leaf.crt" "$work/bent.crt"
openssl x509 -in "$work/leaf.crt" -outform DER -out "$work/d"
python3 - "$work/d" "$work/bent.crt" <<'P'
import base64, sys
d = bytearray(open(sys.argv[1], "rb").read())
d[-1] ^= 1
open(sys.argv[2], "w").write("-----BEGIN CERTIFICATE-----\n" + base64.encodebytes(bytes(d)).decode() + "-----END CERTIFICATE-----\n")
P
chain changed bent middle
for k in leaf other rsaleaf; do openssl pkcs8 -topk8 -nocrypt -in "$work/$k.pem" -outform DER -out $k.key; done
