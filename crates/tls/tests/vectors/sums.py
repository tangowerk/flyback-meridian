"""The hash (SHA-256) of all that OpenSSL makes of some thousand inputs, so that every way through ring's code for long and short ones is taken: for make.sh."""
import ctypes
import ctypes.util
import hashlib

crypto = ctypes.CDLL(ctypes.util.find_library("crypto"))
for name in ("EVP_CIPHER_CTX_new", "EVP_chacha20_poly1305", "EVP_aes_128_gcm", "EVP_aes_256_gcm"):
    getattr(crypto, name).restype = ctypes.c_void_p
LENGTHS = [*range(1100), 4096, 16383, 16384, 16401]
DATA = bytes(i * 7 + (i >> 8) & 255 for i in range(1 << 16))


def seal(cipher, key, nonce, aad, text):
    c, out, n, tag = ctypes.c_void_p(crypto.EVP_CIPHER_CTX_new()), ctypes.create_string_buffer(len(text) + 16), ctypes.c_int(), ctypes.create_string_buffer(16)
    good = crypto.EVP_EncryptInit_ex(c, ctypes.c_void_p(cipher()), None, key, nonce)
    good &= crypto.EVP_EncryptUpdate(c, None, ctypes.byref(n), aad, len(aad)) if aad else 1
    good &= crypto.EVP_EncryptUpdate(c, out, ctypes.byref(n), text, len(text)) if text else 1
    good &= crypto.EVP_EncryptFinal_ex(c, ctypes.create_string_buffer(16), ctypes.byref(n))
    good &= crypto.EVP_CIPHER_CTX_ctrl(c, 0x10, 16, tag)
    crypto.EVP_CIPHER_CTX_free(c)
    assert good == 1
    return out.raw[:len(text)] + tag.raw


for name, cipher, size in (("CHACHA20_POLY1305", crypto.EVP_chacha20_poly1305, 32), ("AES_128_GCM", crypto.EVP_aes_128_gcm, 16), ("AES_256_GCM", crypto.EVP_aes_256_gcm, 32)):
    total = hashlib.sha256()
    for n in LENGTHS:
        total.update(seal(cipher, DATA[1:1 + size], n.to_bytes(12, "little"), DATA[:n % 40], DATA[n % 9:n % 9 + n]))
    print("sum", name, total.hexdigest())
for name in ("SHA256", "SHA384", "SHA512"):
    total = hashlib.sha256()
    for n in LENGTHS:
        total.update(hashlib.new(name.lower(), DATA[n % 9:n % 9 + n]).digest())
    print("sum", name, total.hexdigest())
