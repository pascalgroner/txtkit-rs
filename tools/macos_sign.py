"""Signing and notarising of the macOS packages, shared by package.py and make_dmg.py.

Set by the release workflow, or by hand for a local build (without them the result is ad-hoc signed only):

    MACOS_SIGN_IDENTITY    "Developer ID Application: <name> (<team id>)"
    MACOS_NOTARY_PROFILE   a profile made with `xcrun notarytool store-credentials`
    MACOS_NOTARY_KEYCHAIN  the keychain that holds the profile, when it is not the login keychain
"""
import json
import os
import pathlib
import subprocess
import sys
import tempfile

IDENTITY = os.environ.get("MACOS_SIGN_IDENTITY", "")
PROFILE = os.environ.get("MACOS_NOTARY_PROFILE", "")
KEYCHAIN = os.environ.get("MACOS_NOTARY_KEYCHAIN", "")
NOTARISES = bool(IDENTITY and PROFILE)


def sign(path):
    """Sign an app bundle or a disk image."""
    command = ["codesign", "--force", "--sign", IDENTITY or "-"]
    if IDENTITY:
        command.append("--timestamp")
        if str(path).endswith(".app"):
            command += ["--options", "runtime"]  # the hardened runtime, which Apple asks for
    subprocess.run([*command, str(path)], check=True)


def _notarytool(*args):
    keychain = ["--keychain", KEYCHAIN] if KEYCHAIN else []
    command = ["xcrun", "notarytool", *args, "--keychain-profile", PROFILE, *keychain]
    return subprocess.run(command, capture_output=True, text=True)


def notarise(path):
    """Send a signed app or disk image to Apple and attach the ticket. Does nothing without a profile."""
    if not NOTARISES:
        return
    path = pathlib.Path(path)
    with tempfile.TemporaryDirectory() as tmp:
        upload = path
        if path.suffix == ".app":  # the service takes archives, not folders
            upload = pathlib.Path(tmp) / "app.zip"
            subprocess.run(["ditto", "-c", "-k", "--keepParent", str(path), str(upload)], check=True)
        result = _notarytool("submit", str(upload), "--wait", "--timeout", "30m", "--output-format", "json")
    try:
        answer = json.loads(result.stdout)
    except ValueError:
        answer = {}
    # the exit code alone does not tell: a refused submission can end with 0
    if answer.get("status") != "Accepted":
        log = _notarytool("log", answer["id"]).stdout if "id" in answer else ""
        sys.exit(f"notarising {path.name} failed: {result.stdout}{result.stderr}{log}")
    subprocess.run(["xcrun", "stapler", "staple", str(path)], check=True)
