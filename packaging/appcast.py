import base64
import re
import subprocess
import sys
import tempfile
from email.utils import formatdate
from pathlib import Path
from xml.etree import ElementTree as xml

PUBLIC_KEY = "s4IvLrN8q7QPy2yRDcx+D3B0bz1u1mXOiONI6Cl6xZo="
SPARKLE = "http://www.andymatuschak.org/xml-namespaces/sparkle"
RELEASES = "https://github.com/loidnoir/noiets/releases"


def verify_signature(dmg, signature):
    openssl = subprocess.check_output(["brew", "--prefix", "openssl@3"], text=True).strip()
    with tempfile.TemporaryDirectory() as temp:
        key = Path(temp) / "public.der"
        sig = Path(temp) / "signature"
        key.write_bytes(bytes.fromhex("302a300506032b6570032100") + base64.b64decode(PUBLIC_KEY))
        sig.write_bytes(base64.b64decode(signature, validate=True))
        subprocess.run(
            [f"{openssl}/bin/openssl", "pkeyutl", "-verify", "-rawin", "-pubin",
             "-inkey", key, "-keyform", "DER", "-sigfile", sig, "-in", dmg],
            stdout=sys.stderr, check=True,
        )


def appcast(tag, dmg, signature):
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
        raise SystemExit("Expected a stable version tag such as v0.2.0")
    version = tag[1:]
    if dmg.name != f"Noiets-{version}.dmg" or not dmg.is_file() or dmg.is_symlink():
        raise SystemExit("The DMG does not match the release tag")
    verify_signature(dmg, signature)
    rss = xml.Element("rss", {"version": "2.0", "xmlns:sparkle": SPARKLE})
    channel = xml.SubElement(rss, "channel")
    xml.SubElement(channel, "title").text = "Noiets"
    item = xml.SubElement(channel, "item")
    xml.SubElement(item, "title").text = version
    xml.SubElement(item, "pubDate").text = formatdate(usegmt=True)
    xml.SubElement(item, "sparkle:version").text = version
    xml.SubElement(item, "sparkle:shortVersionString").text = version
    xml.SubElement(item, "sparkle:minimumSystemVersion").text = "14.0"
    if version == "0.2.0":
        xml.SubElement(item, "description").text = (
            "Noiets now uses Rust and GPUI. Save your work before updating. "
            "On first launch, choose File → Open Vault… to reopen your notes. "
            "Swift settings and saved views are not imported."
        )
    xml.SubElement(item, "enclosure", {
        "url": f"{RELEASES}/download/{tag}/{dmg.name}",
        "length": str(dmg.stat().st_size),
        "type": "application/octet-stream",
        "sparkle:edSignature": signature,
    })
    xml.indent(rss)
    return xml.tostring(rss, encoding="utf-8", xml_declaration=True)


if __name__ == "__main__":
    _, tag, filename, signature = sys.argv
    sys.stdout.buffer.write(appcast(tag, Path(filename), signature))
