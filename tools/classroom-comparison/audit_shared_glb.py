"""Count scene-instanced triangles and exact zero-area faces in the shared GLB."""
import argparse
import hashlib
import json
import struct
from pathlib import Path

import numpy as np

p = argparse.ArgumentParser()
p.add_argument("input", type=Path)
a = p.parse_args()
with a.input.open("rb") as source:
    magic, version, byte_count = struct.unpack("<4sII", source.read(12))
    assert (magic, version) == (b"glTF", 2)
    assert byte_count == a.input.stat().st_size
    n, kind = struct.unpack("<I4s", source.read(8))
    assert kind == b"JSON"
    doc = json.loads(source.read(n))
    n, kind = struct.unpack("<I4s", source.read(8))
    assert kind == b"BIN\x00"
    buf = source.read(n)
types = {5121: np.uint8, 5123: "<u2", 5125: "<u4", 5126: "<f4"}


def read_accessor(index):
    accessor = doc["accessors"][index]
    view = doc["bufferViews"][accessor["bufferView"]]
    assert view.get("buffer", 0) == 0 and "sparse" not in accessor
    channels = {"SCALAR": 1, "VEC3": 3}[accessor["type"]]
    dt = np.dtype(types[accessor["componentType"]])
    return np.ndarray(
        (accessor["count"], channels), dtype=dt, buffer=buf,
        offset=view.get("byteOffset", 0) + accessor.get("byteOffset", 0),
        strides=(view.get("byteStride", dt.itemsize * channels), dt.itemsize),
    )


def transform(node):
    if "matrix" in node:
        return np.asarray(node["matrix"], np.float32).reshape((4, 4), order="F")
    x, y, z, w = node.get("rotation", [0, 0, 0, 1])
    m = np.eye(4, dtype=np.float32)
    m[:3, :3] = np.array([
        [1 - 2*y*y - 2*z*z, 2*x*y - 2*z*w, 2*x*z + 2*y*w],
        [2*x*y + 2*z*w, 1 - 2*x*x - 2*z*z, 2*y*z - 2*x*w],
        [2*x*z - 2*y*w, 2*y*z + 2*x*w, 1 - 2*x*x - 2*y*y],
    ], np.float32) * np.asarray(node.get("scale", [1, 1, 1]), np.float32)
    m[:3, 3] = node.get("translation", [0, 0, 0])
    return m


def counts(node_index, parent, ancestors):
    assert node_index not in ancestors, "cyclic glTF scene node"
    node = doc["nodes"][node_index]
    mat = parent @ transform(node)
    num, zero = 0, 0
    for child in node.get("children", []):
        q, z = counts(child, mat, ancestors | {node_index})
        num += q
        zero += z
    if "mesh" not in node:
        return num, zero
    for primitive in doc["meshes"][node["mesh"]]["primitives"]:
        assert primitive.get("mode", 4) == 4, "audit expects a triangle list"
        v = read_accessor(primitive["attributes"]["POSITION"])
        idx = (read_accessor(primitive["indices"]).reshape(-1, 3) if "indices" in primitive
               else np.arange(len(v)).reshape(-1, 3))
        world = v @ mat[:3, :3].T + mat[:3, 3]
        aa, b, c = world[idx].transpose(1, 0, 2)
        num += len(idx)
        zero += int(np.sum(np.all(np.cross(b - aa, c - aa) == 0, axis=1)))
    return num, zero


results = [counts(i, np.eye(4, dtype=np.float32), set())
           for i in doc["scenes"][doc.get("scene", 0)]["nodes"]]
num, zero = map(sum, zip(*results))
with a.input.open("rb") as source:
    sha = hashlib.file_digest(source, "sha256").hexdigest()
print(json.dumps({"sha256": sha, "instanced_triangles": num,
                  "zero_area_triangles": zero, "nonzero_area_triangles": num - zero}, indent=2))
