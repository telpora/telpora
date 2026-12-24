#!/usr/bin/env python3
"""Dual-sign SHA256SUMS.txt using established system tools only (OpenSSL + OpenSSH).

Zero hand-rolled crypto, zero pip dependencies:
  1. SHA256SUMS.txt.sig    — raw 64-byte hex Ed25519 signature via `openssl pkeyutl -sign -rawin`
                             (verified natively in Rust by `ed25519-dalek`).
  2. SHA256SUMS.txt.sshsig — OpenSSH signature via `ssh-keygen -Y sign -n telpora-release`
                             (verified natively on stock macOS/Linux/Windows via `ssh-keygen -Y verify`).

Security invariants:
  - Private & public keys are read strictly from environment variables (never CLI args).
  - Never prints private key material.
  - Fails closed on tag pushes when TELPORA_SIGNING_PRIVATE_KEY is missing.
  - Fails closed on public-key mismatch.
"""

import base64
import os
import shutil
import struct
import subprocess
import sys
import tempfile

# RFC 8410 fixed ASN.1 DER prefixes for Ed25519 key containers (encoding only, zero crypto math)
_ED25519_PKCS8_PREFIX = bytes.fromhex("302e020100300506032b657004220420")
_ED25519_SPKI_PREFIX = bytes.fromhex("302a300506032b6570032100")


def _ssh_str(data: bytes) -> bytes:
    return struct.pack(">I", len(data)) + data


def _read_ssh_str(buf: bytes, off: int) -> tuple[bytes, int]:
    (length,) = struct.unpack(">I", buf[off : off + 4])
    off += 4
    return buf[off : off + length], off + length


def _parse_openssh_ed25519_priv(raw_priv: str) -> tuple[bytes, bytes]:
    lines = [ln.strip() for ln in raw_priv.splitlines() if ln.strip() and not ln.startswith("-----")]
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
    pub_bytes, poff = _read_ssh_str(priv, poff)
    sk_bytes, _ = _read_ssh_str(priv, poff)
    return sk_bytes[:32], pub_bytes


def _parse_seed_and_optional_pub(raw_priv: str) -> tuple[bytes, bytes | None]:
    stripped = raw_priv.strip()
    if stripped.startswith("-----BEGIN OPENSSH PRIVATE KEY-----"):
        return _parse_openssh_ed25519_priv(stripped)
    if len(stripped) == 64:
        return bytes.fromhex(stripped), None
    raw = base64.b64decode(stripped)
    if len(raw) == 32:
        return raw, None
    raise ValueError(
        "Unrecognized TELPORA_SIGNING_PRIVATE_KEY format (expected OpenSSH PEM, 64-char hex, or 32-byte base64)"
    )


def _parse_pubkey_bytes(raw_pub: str) -> bytes:
    stripped = raw_pub.strip()
    if stripped.startswith("ssh-ed25519 "):
        blob = base64.b64decode(stripped.split()[1])
        key_type, off = _read_ssh_str(blob, 0)
        if key_type != b"ssh-ed25519":
            raise ValueError("TELPORA_SIGNING_PUBLIC_KEY must be ssh-ed25519")
        pub, _ = _read_ssh_str(blob, off)
        if len(pub) != 32:
            raise ValueError("Invalid Ed25519 public key length")
        return pub
    if len(stripped) == 64:
        return bytes.fromhex(stripped)
    raw = base64.b64decode(stripped)
    if len(raw) == 32:
        return raw
    raise ValueError(
        "Unrecognized TELPORA_SIGNING_PUBLIC_KEY format (expected ssh-ed25519, 64-char hex, or 32-byte base64)"
    )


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
    return (
        "-----BEGIN OPENSSH PRIVATE KEY-----\n" + "\n".join(lines) + "\n-----END OPENSSH PRIVATE KEY-----\n"
    ).encode("ascii")


def _extract_raw_pub_from_spki_der(spki_der: bytes) -> bytes:
    if len(spki_der) != 44 or not spki_der.startswith(_ED25519_SPKI_PREFIX):
        raise ValueError("Unexpected OpenSSL Ed25519 SPKI DER output")
    return spki_der[len(_ED25519_SPKI_PREFIX) :]


def main() -> int:
    raw_priv = os.environ.get("TELPORA_SIGNING_PRIVATE_KEY", "").strip()
    is_tag_push = os.environ.get("IS_TAG_PUSH", "false").lower() == "true"
    sums_path = os.environ.get("SUMS_PATH", "SHA256SUMS.txt")

    if not raw_priv:
        if is_tag_push:
            print(
                "::error::TELPORA_SIGNING_PRIVATE_KEY is required on release tags — refusing unsigned release.",
                file=sys.stderr,
            )
            return 1
        print(
            "::warning::TELPORA_SIGNING_PRIVATE_KEY is not set; skipping .sig and .sshsig on non-tag dispatch.",
            file=sys.stderr,
        )
        return 0

    openssl_bin = shutil.which("openssl")
    ssh_keygen_bin = shutil.which("ssh-keygen")
    if not openssl_bin:
        print("Error: openssl is required to produce raw Ed25519 signature.", file=sys.stderr)
        return 1
    if not ssh_keygen_bin:
        print("Error: ssh-keygen is required to produce OpenSSH .sshsig signature.", file=sys.stderr)
        return 1

    seed, embedded_pub = _parse_seed_and_optional_pub(raw_priv)
    raw_pub = os.environ.get("TELPORA_SIGNING_PUBLIC_KEY", "").strip()
    expected_pub = _parse_pubkey_bytes(raw_pub) if raw_pub else None

    tmp_dir = tempfile.mkdtemp(prefix="telpora-sign-")
    try:
        # 1. Write RFC 8410 DER PKCS#8 private key (mode 0600) and derive public key via OpenSSL
        priv_der_path = os.path.join(tmp_dir, "priv.der")
        with open(priv_der_path, "wb") as fh:
            fh.write(_ED25519_PKCS8_PREFIX + seed)
        os.chmod(priv_der_path, 0o600)

        derived_spki_path = os.path.join(tmp_dir, "derived_pub.der")
        subprocess.run(
            [
                openssl_bin,
                "pkey",
                "-inform",
                "DER",
                "-in",
                priv_der_path,
                "-pubout",
                "-outform",
                "DER",
                "-out",
                derived_spki_path,
            ],
            check=True,
        )
        with open(derived_spki_path, "rb") as fh:
            derived_pub = _extract_raw_pub_from_spki_der(fh.read())

        if embedded_pub is not None and embedded_pub != derived_pub:
            print("Error: OpenSSH private key public component does not match derived Ed25519 key.", file=sys.stderr)
            return 1
        if expected_pub is not None and expected_pub != derived_pub:
            print("Error: TELPORA_SIGNING_PUBLIC_KEY does not match TELPORA_SIGNING_PRIVATE_KEY.", file=sys.stderr)
            return 1

        # 2. Sign raw 64-byte Ed25519 signature via OpenSSL (`pkeyutl -sign -rawin`)
        raw_sig_path = os.path.join(tmp_dir, "raw.sig")
        subprocess.run(
            [
                openssl_bin,
                "pkeyutl",
                "-sign",
                "-keyform",
                "DER",
                "-inkey",
                priv_der_path,
                "-rawin",
                "-in",
                sums_path,
                "-out",
                raw_sig_path,
            ],
            check=True,
        )
        verify_spki_path = derived_spki_path
        if expected_pub is not None:
            verify_spki_path = os.path.join(tmp_dir, "expected_pub.der")
            with open(verify_spki_path, "wb") as fh:
                fh.write(_ED25519_SPKI_PREFIX + expected_pub)

        subprocess.run(
            [
                openssl_bin,
                "pkeyutl",
                "-verify",
                "-pubin",
                "-keyform",
                "DER",
                "-inkey",
                verify_spki_path,
                "-rawin",
                "-in",
                sums_path,
                "-sigfile",
                raw_sig_path,
            ],
            check=True,
            stdout=subprocess.DEVNULL,
        )

        with open(raw_sig_path, "rb") as fh:
            raw_sig = fh.read()
        if len(raw_sig) != 64:
            print(f"Error: expected 64-byte raw Ed25519 signature, got {len(raw_sig)} bytes.", file=sys.stderr)
            return 1
        with open(f"{sums_path}.sig", "w", encoding="utf-8") as fh:
            fh.write(raw_sig.hex() + "\n")

        # 3. Sign & verify OpenSSH `.sshsig` via `ssh-keygen -Y sign/verify`
        ssh_priv_path = os.path.join(tmp_dir, "release_ed25519")
        signers_path = os.path.join(tmp_dir, "allowed_signers")
        work_sums = os.path.join(tmp_dir, "SHA256SUMS.txt")
        with open(ssh_priv_path, "wb") as fh:
            fh.write(_encode_ssh_privkey(seed, derived_pub))
        os.chmod(ssh_priv_path, 0o600)

        ssh_pub_line = _encode_ssh_pubkey(expected_pub if expected_pub is not None else derived_pub)
        with open(signers_path, "w", encoding="utf-8") as fh:
            fh.write(f"release@telpora.com {ssh_pub_line}\n")
        shutil.copy2(sums_path, work_sums)

        subprocess.run(
            [ssh_keygen_bin, "-q", "-Y", "sign", "-f", ssh_priv_path, "-n", "telpora-release", work_sums],
            check=True,
        )
        with open(work_sums, "rb") as msg_fh:
            subprocess.run(
                [
                    ssh_keygen_bin,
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

    print("Signed and verified SHA256SUMS.txt (.sig via OpenSSL, .sshsig via ssh-keygen).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
