#!/usr/bin/env python3
"""Dual-sign SHA256SUMS.txt using Python stdlib only + ssh-keygen.

Produces:
  1. SHA256SUMS.txt.sig    — raw 64-byte hex Ed25519 signature (Rust ed25519-dalek)
  2. SHA256SUMS.txt.sshsig — OpenSSH ssh-keygen -Y sign signature (stock macOS/Linux/Windows)

Security invariants:
  - Private & public keys are read strictly from environment variables (never CLI args).
  - Never prints private key material.
"""

import base64
import hashlib
import os
import shutil
import struct
import subprocess
import sys
import tempfile

# RFC 8032 Ed25519 constants (pure stdlib, zero pip dependencies)
_P = 2**255 - 19
_L = 2**252 + 27742317777372353535851937790883648493
_D = (-121665 * pow(121666, _P - 2, _P)) % _P
_I = pow(2, (_P - 1) // 4, _P)
_BY = (4 * pow(5, _P - 2, _P)) % _P
_BX = 15112221349535400772501151409588531511454012693041857206046113283949847762202
_B = (_BX % _P, _BY % _P, 1, (_BX * _BY) % _P)


def _ed_add(p1, p2):
    x1, y1, z1, t1 = p1
    x2, y2, z2, t2 = p2
    a = ((y1 - x1) * (y2 - x2)) % _P
    b = ((y1 + x1) * (y2 + x2)) % _P
    c = (2 * _D * t1 * t2) % _P
    d = (2 * z1 * z2) % _P
    e = (b - a) % _P
    f = (d - c) % _P
    g = (d + c) % _P
    h = (b + a) % _P
    return ((e * f) % _P, (g * h) % _P, (f * g) % _P, (e * h) % _P)


def _ed_mul(s: int, pt):
    r = (0, 1, 1, 0)
    while s > 0:
        if s & 1:
            r = _ed_add(r, pt)
        pt = _ed_add(pt, pt)
        s >>= 1
    return r


def _ed_encode(pt) -> bytes:
    x, y, z, _ = pt
    zi = pow(z, _P - 2, _P)
    x = (x * zi) % _P
    y = (y * zi) % _P
    enc = bytearray(y.to_bytes(32, "little"))
    if x & 1:
        enc[31] |= 0x80
    return bytes(enc)


def _ed_recover_x(y: int, sign: int):
    if y >= _P:
        return None
    x2 = (y * y - 1) * pow(_D * y * y + 1, _P - 2, _P) % _P
    if x2 == 0:
        return 0 if sign == 0 else None
    x = pow(x2, (_P + 3) // 8, _P)
    if (x * x - x2) % _P != 0:
        x = (x * _I) % _P
    if (x * x - x2) % _P != 0:
        return None
    if (x & 1) != sign:
        x = _P - x
    return x


def _ed_decode(b: bytes):
    y = int.from_bytes(b, "little") & ((1 << 255) - 1)
    sign = (b[31] >> 7) & 1
    x = _ed_recover_x(y, sign)
    if x is None:
        return None
    return (x, y, 1, (x * y) % _P)


def _ed_keypair_from_seed(seed: bytes):
    h = hashlib.sha512(seed).digest()
    a = int.from_bytes(h[:32], "little")
    a &= (1 << 254) - 8
    a |= 1 << 254
    pub = _ed_encode(_ed_mul(a, _B))
    return a, h[32:], pub


def _ed_sign(seed: bytes, msg: bytes) -> tuple[bytes, bytes]:
    a, prefix, pub = _ed_keypair_from_seed(seed)
    r = int.from_bytes(hashlib.sha512(prefix + msg).digest(), "little") % _L
    rb = _ed_encode(_ed_mul(r, _B))
    k = int.from_bytes(hashlib.sha512(rb + pub + msg).digest(), "little") % _L
    s = (r + k * a) % _L
    return rb + s.to_bytes(32, "little"), pub


def _ed_verify(pub: bytes, msg: bytes, sig: bytes) -> bool:
    if len(pub) != 32 or len(sig) != 64:
        return False
    a_pt = _ed_decode(pub)
    r_pt = _ed_decode(sig[:32])
    s = int.from_bytes(sig[32:], "little")
    if a_pt is None or r_pt is None or s >= _L:
        return False
    k = int.from_bytes(hashlib.sha512(sig[:32] + pub + msg).digest(), "little") % _L
    return _ed_encode(_ed_mul(s, _B)) == _ed_encode(_ed_add(r_pt, _ed_mul(k, a_pt)))


def _ssh_str(data: bytes) -> bytes:
    return struct.pack(">I", len(data)) + data


def _read_ssh_str(buf: bytes, off: int) -> tuple[bytes, int]:
    (length,) = struct.unpack(">I", buf[off : off + 4])
    off += 4
    return buf[off : off + length], off + length


def _encode_ssh_pubkey(pub: bytes) -> str:
    blob = _ssh_str(b"ssh-ed25519") + _ssh_str(pub)
    return f"ssh-ed25519 {base64.b64encode(blob).decode('ascii')} release@telpora.com"


def _encode_ssh_privkey(seed: bytes, pub: bytes) -> bytes:
    pub_blob = _ssh_str(b"ssh-ed25519") + _ssh_str(pub)
    check = b"\x11\x22\x33\x44"
    priv_section = (
        check
        + check
        + _ssh_str(b"ssh-ed25519")
        + _ssh_str(pub)
        + _ssh_str(seed + pub)
        + _ssh_str(b"release@telpora.com")
    )
    pad_len = (8 - (len(priv_section) % 8)) % 8
    priv_section += bytes(range(1, pad_len + 1))
    body = (
        b"openssh-key-v1\x00"
        + _ssh_str(b"none")
        + _ssh_str(b"none")
        + _ssh_str(b"")
        + struct.pack(">I", 1)
        + _ssh_str(pub_blob)
        + _ssh_str(priv_section)
    )
    b64 = base64.b64encode(body).decode("ascii")
    lines = [b64[i : i + 70] for i in range(0, len(b64), 70)]
    return ("-----BEGIN OPENSSH PRIVATE KEY-----\n" + "\n".join(lines) + "\n-----END OPENSSH PRIVATE KEY-----\n").encode(
        "ascii"
    )


def _parse_seed(raw_priv: str) -> bytes:
    stripped = raw_priv.strip()
    if stripped.startswith("-----BEGIN OPENSSH PRIVATE KEY-----"):
        lines = [ln.strip() for ln in stripped.splitlines() if ln.strip() and not ln.startswith("-----")]
        blob = base64.b64decode("".join(lines))
        if not blob.startswith(b"openssh-key-v1\x00"):
            raise ValueError("Unsupported OpenSSH private key header")
        off = len(b"openssh-key-v1\x00")
        cipher, off = _read_ssh_str(blob, off)
        if cipher != b"none":
            raise ValueError("Encrypted OpenSSH signing keys are not supported")
        _, off = _read_ssh_str(blob, off)  # kdfname
        _, off = _read_ssh_str(blob, off)  # kdfoptions
        (nkeys,) = struct.unpack(">I", blob[off : off + 4])
        off += 4
        if nkeys != 1:
            raise ValueError(f"Expected 1 key in OpenSSH file, got {nkeys}")
        _, off = _read_ssh_str(blob, off)  # public key
        priv, _ = _read_ssh_str(blob, off)
        poff = 8  # checkint1 + checkint2
        key_type, poff = _read_ssh_str(priv, poff)
        if key_type != b"ssh-ed25519":
            raise ValueError("TELPORA_SIGNING_PRIVATE_KEY must be an Ed25519 key")
        _, poff = _read_ssh_str(priv, poff)  # pubkey
        sk_bytes, _ = _read_ssh_str(priv, poff)
        return sk_bytes[:32]
    if len(stripped) == 64:
        return bytes.fromhex(stripped)
    raw = base64.b64decode(stripped)
    if len(raw) == 32:
        return raw
    raise ValueError("Unrecognized TELPORA_SIGNING_PRIVATE_KEY format (expected OpenSSH PEM, 64-char hex, or 32-byte base64)")


def _parse_pubkey(raw_pub: str) -> bytes:
    stripped = raw_pub.strip()
    if stripped.startswith("ssh-ed25519 "):
        blob = base64.b64decode(stripped.split()[1])
        key_type, off = _read_ssh_str(blob, 0)
        if key_type != b"ssh-ed25519":
            raise ValueError("TELPORA_SIGNING_PUBLIC_KEY must be ssh-ed25519")
        pub, _ = _read_ssh_str(blob, off)
        return pub
    if len(stripped) == 64:
        return bytes.fromhex(stripped)
    return base64.b64decode(stripped)


def main() -> int:
    raw_priv = os.environ.get("TELPORA_SIGNING_PRIVATE_KEY", "").strip()
    is_tag_push = os.environ.get("IS_TAG_PUSH", "false").lower() == "true"
    sums_path = os.environ.get("SUMS_PATH", "SHA256SUMS.txt")

    if not raw_priv:
        if is_tag_push:
            print("::error::TELPORA_SIGNING_PRIVATE_KEY is required on release tags — refusing unsigned release.", file=sys.stderr)
            return 1
        print("::warning::TELPORA_SIGNING_PRIVATE_KEY is not set; skipping .sig and .sshsig on non-tag dispatch.", file=sys.stderr)
        return 0

    seed = _parse_seed(raw_priv)
    with open(sums_path, "rb") as fh:
        data = fh.read()

    sig, derived_pub = _ed_sign(seed, data)
    raw_pub = os.environ.get("TELPORA_SIGNING_PUBLIC_KEY", "").strip()
    expected_pub = _parse_pubkey(raw_pub) if raw_pub else derived_pub

    if not _ed_verify(expected_pub, data, sig):
        print("Error: Ed25519 self-verification failed against TELPORA_SIGNING_PUBLIC_KEY.", file=sys.stderr)
        return 1

    # 1. Raw 64-byte hex Ed25519 signature (Rust `ed25519-dalek`)
    with open(f"{sums_path}.sig", "w", encoding="utf-8") as fh:
        fh.write(sig.hex() + "\n")

    # 2. OpenSSH signature (stock macOS/Linux/Windows `ssh-keygen -Y verify`)
    ssh_pub_line = _encode_ssh_pubkey(derived_pub)
    tmp_dir = tempfile.mkdtemp(prefix="telpora-sign-")
    try:
        priv_path = os.path.join(tmp_dir, "release_ed25519")
        signers_path = os.path.join(tmp_dir, "allowed_signers")
        work_sums = os.path.join(tmp_dir, "SHA256SUMS.txt")
        with open(priv_path, "wb") as fh:
            fh.write(_encode_ssh_privkey(seed, derived_pub))
        os.chmod(priv_path, 0o600)
        with open(signers_path, "w", encoding="utf-8") as fh:
            fh.write(f"release@telpora.com {ssh_pub_line}\n")
        shutil.copy2(sums_path, work_sums)

        subprocess.run(
            ["ssh-keygen", "-q", "-Y", "sign", "-f", priv_path, "-n", "telpora-release", work_sums],
            check=True,
        )
        with open(work_sums, "rb") as msg_fh:
            subprocess.run(
                [
                    "ssh-keygen",
                    "-Y",
                    "verify",
                    "-f",
                    signers_path,
                    "-I",
                    "release@telpora.com",
                    "-n",
                    "telpora-release",
                    "-s",
                    f"{work_sums}.sig",
                ],
                stdin=msg_fh,
                check=True,
                stdout=subprocess.DEVNULL,
            )
        shutil.copy2(f"{work_sums}.sig", f"{sums_path}.sshsig")
    finally:
        shutil.rmtree(tmp_dir, ignore_errors=True)

    print("Signed and verified SHA256SUMS.txt (.sig + .sshsig).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
