#!/usr/bin/env bash
# Makes known.txt, what OpenSSL calculates, for src/vectors.rs. The keys are made for this and worth nothing. Needs openssl 3.4 and python.
#   sign NAME KEY SIGNATURE     over "luneo-beam"; NAME is the scheme's in TLS
#   agree CURVE OURS THEIRS SECRET
#   sum NAME HASH               see sums.py
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
hex() { od -An -v -tx1 | tr -d ' \n'; }
printf luneo-beam > "$work/message"
# NAME KEY BYTES_OF_KEY [options]: BYTES_OF_KEY from the end of the public key are the key itself, 0: PKCS #1.
sign() {
    name=$1 key=$work/$2.pem bytes=$3
    shift 3
    if [ "$bytes" = 0 ]; then public=$(openssl rsa -in "$key" -RSAPublicKey_out -outform DER 2>/dev/null | hex)
    else public=$(openssl pkey -in "$key" -pubout -outform DER | tail -c "$bytes" | hex); fi
    openssl pkeyutl -sign -rawin -inkey "$key" -in "$work/message" -out "$work/signature" "$@"
    echo "sign $name $public $(hex < "$work/signature")"
}
{
    for bits in 1024 2048 3072 4096; do
        openssl genpkey -quiet -algorithm RSA -pkeyopt rsa_keygen_bits:$bits -out "$work/rsa$bits.pem"
        for sha in 256 384 512; do
            # Too short for that, and for being believed.
            [ $bits$sha != 1024512 ] || continue
            sign RSA_PKCS1_SHA$sha rsa$bits 0 -digest sha$sha
            sign RSA_PSS_SHA$sha rsa$bits 0 -digest sha$sha -pkeyopt rsa_padding_mode:pss -pkeyopt rsa_pss_saltlen:digest
        done
    done
    for curve in 256 384; do
        openssl genpkey -quiet -algorithm EC -pkeyopt ec_paramgen_curve:P-$curve -out "$work/ec$curve.pem"
        sign ECDSA_NISTP${curve}_SHA$curve ec$curve $((curve / 4 + 1)) -digest sha$curve
    done
    openssl genpkey -quiet -algorithm ED25519 -out "$work/ed.pem"
    sign ED25519 ed 32
    for curve in X25519 P-256 P-384; do
        for who in a b; do
            case $curve in
                X25519) bytes=32 public=32; openssl genpkey -quiet -algorithm X25519 -out "$work/$who.pem" ;;
                *) bytes=$((${curve#P-} / 8)) public=$((${curve#P-} / 4 + 1)); openssl genpkey -quiet -algorithm EC -pkeyopt ec_paramgen_curve:$curve -out "$work/$who.pem" ;;
            esac
        done
        ours=$(openssl pkey -in "$work/a.pem" -text -noout | sed -n '/^priv:/,/^pub:/p' | grep '^ ' | tr -d ' :\n')
        theirs=$(openssl pkey -in "$work/b.pem" -pubout -outform DER | tail -c $public | hex)
        openssl pkey -in "$work/b.pem" -pubout -out "$work/b.pub"
        # Its text has a zero in front of some numbers.
        echo "agree $curve ${ours: -$((bytes * 2))} $theirs $(openssl pkeyutl -derive -inkey "$work/a.pem" -peerkey "$work/b.pub" | hex)"
    done
    python3 sums.py
} > known.txt
