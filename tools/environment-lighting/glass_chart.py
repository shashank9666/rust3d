"""Opt-in glass thickness fixture from Adobe's unmodified CC0 TransmissionTest."""
import argparse
import hashlib
import json
from pathlib import Path
import struct


def chart(source: Path, dest: Path) -> None:
    raw = source.read_bytes()
    if hashlib.sha256(raw).hexdigest() != "dd9732dae5517f8605ad4324d78b077b969c3e8357c056280d0a4e4b67797d15":
        raise ValueError("Expected Khronos' glTF-Binary TransmissionTest.glb")
    length = int.from_bytes(raw[12:16], "little")
    data = json.loads(raw[20:20+length])
    data["extensionsUsed"].append("KHR_materials_volume")
    for material in data["materials"]:
        if "KHR_materials_transmission" in material.get("extensions", {}):
            material["extensions"]["KHR_materials_volume"] = {"thicknessFactor": 0.06}
    encoded = json.dumps(data).encode()
    encoded += b" " * (-len(encoded) % 4)
    header = raw[:8] + struct.pack("<II", len(raw) + len(encoded) - length, len(encoded))
    with dest.open("xb") as output:
        output.write(header + raw[16:20] + encoded + raw[20+length:])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("dest", type=Path)
    args = parser.parse_args()
    chart(args.source, args.dest)
