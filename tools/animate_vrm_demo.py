#!/usr/bin/env python3
"""
Inject a small demo animation into a Rust3D scene manifest (scene.re5.json).

What it does (for one rigged/VRM actor):
- extends sequence duration
- adds transform track keys (walk forward + bob)
- adds body pose keys (Pelvis/Head sway)
- adds Face keys (Happy/Surprised/Blink pulse)
- adds Mouth keys (A/O/Ah/Relax)
- adds left/right hand IK target keys and foot target keys (small motion)

Usage:
  python tools/animate_vrm_demo.py <project_dir> [--actor "Name"] [--actor-index N]

The original manifest is backed up to scene.re5.json.bak-demo once.
"""
from __future__ import annotations

import argparse
import json
import math
import shutil
from pathlib import Path


FACE = ["Happy", "Angry", "Sad", "Relaxed", "Surprised", "Blink", "BlinkLeft", "BlinkRight"]
MOUTH = ["A", "O", "Relax", "Frown", "Ah"]


def load_manifest(project: Path) -> dict:
    path = project / "scene.re5.json"
    if not path.exists():
        raise SystemExit(f"missing manifest: {path}")
    return json.loads(path.read_text(encoding="utf-8"))


def save_manifest(project: Path, data: dict) -> None:
    path = project / "scene.re5.json"
    bak = project / "scene.re5.json.bak-demo"
    if not bak.exists():
        shutil.copy2(path, bak)
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def pick_actor(data: dict, name: str | None, index: int | None) -> int:
    actors = data.get("actors", [])
    if index is not None:
        if index < 0 or index >= len(actors):
            raise SystemExit(f"actor index out of range: {index}")
        return index
    if name:
        needle = name.lower()
        for i, a in enumerate(actors):
            if needle in str(a.get("name", "")).lower():
                return i
        raise SystemExit(f"no actor name contains: {name!r}")
    # Prefer a rigged/skinned character-looking actor: one with playback/face/mouth fields or any actor.
    for i, a in enumerate(actors):
        if "asset" in a and not a.get("scene"):
            return i
    if not actors:
        raise SystemExit("project has no actors")
    return 0


def pose(position, rotation, scale=1.0, scale_axes=None, interp="Linear"):
    out = {
        "position": list(position),
        "rotation": list(rotation),
        "scale": float(scale),
        "interpolation": interp,
    }
    if scale_axes is not None:
        out["scale_axes"] = list(scale_axes)
    return out


def ensure_map(container: dict, key: str) -> dict:
    val = container.get(key)
    if not isinstance(val, dict):
        val = {}
        container[key] = val
    return val


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("project", nargs="?", default=".")
    ap.add_argument("--actor", help="actor name substring")
    ap.add_argument("--actor-index", type=int)
    args = ap.parse_args()

    project = Path(args.project).resolve()
    data = load_manifest(project)
    idx = pick_actor(data, args.actor, args.actor_index)
    actor = data["actors"][idx]
    seq = data.setdefault("sequence", {})
    fps = int(seq.get("fps", 24) or 24)
    duration = max(int(seq.get("duration_frames", 120) or 120), 120)
    seq["fps"] = fps
    seq["duration_frames"] = duration

    # Transform walk track (actor-local authored pose in project coords).
    tracks = ensure_map(seq, "tracks")
    track = ensure_map(tracks, str(idx))
    base_pos = actor.get("position", [0.0, 0.0, 0.0])
    base_rot = actor.get("rotation", [0.0, 0.0, 0.0])
    base_scale = float(actor.get("scale", 1.0) or 1.0)
    base_axes = actor.get("scale_axes", [1.0, 1.0, 1.0])
    steps = 8
    for i in range(steps + 1):
        frame = int(i * (duration - 1) / steps)
        t = i / steps
        bob = 0.03 * math.sin(t * math.pi * 4)
        sway = 4.0 * math.sin(t * math.pi * 2)
        pos = [base_pos[0] + 0.15 * t, base_pos[1] + bob, base_pos[2] + 0.8 * t]
        rot = [base_rot[0], base_rot[1] + sway, base_rot[2]]
        track[str(frame)] = pose(pos, rot, base_scale, base_axes, "EaseInOut" if i not in (0, steps) else "Linear")

    # Face expressions.
    face_keys = ensure_map(actor, "face_keys")
    def set_face(name, points):
        if name not in FACE:
            return
        m = ensure_map(face_keys, name)
        for f, v in points:
            m[str(int(f))] = float(v)
    set_face("Happy", [(0, 0.0), (20, 0.8), (50, 0.2), (80, 0.9), (119, 0.0)])
    set_face("Surprised", [(30, 0.0), (45, 0.7), (60, 0.0)])
    set_face("Blink", [(10, 0.0), (12, 1.0), (16, 0.0), (70, 0.0), (72, 1.0), (76, 0.0)])

    # Mouth shapes.
    mouth_keys = ensure_map(actor, "mouth_keys")
    mouth_seq = [("A", 5), ("O", 25), ("Ah", 45), ("A", 65), ("O", 85), ("Relax", 105)]
    for shape, f in mouth_seq:
        mouth_keys[str(f)] = shape

    # Body pose (Pelvis/Head) - vec3 offsets.
    body_pose = ensure_map(actor, "body_pose_keys")
    pelvis = ensure_map(body_pose, "Pelvis")
    head = ensure_map(body_pose, "Head")
    for f in range(0, duration, 10):
        t = f / max(1, duration - 1)
        pelvis[str(f)] = [0.0, 0.02 * math.sin(t * math.pi * 4), 0.01 * math.sin(t * math.pi * 2)]
        head[str(f)] = [0.05 * math.sin(t * math.pi * 2), 0.03 * math.sin(t * math.pi * 4), 0.0]

    # Raw blendshape demo (slot 0 if present on rig; harmless if absent/invalid for actor).
    raw = ensure_map(actor, "raw_morph_keys")
    slot0 = ensure_map(raw, "0")
    for f, v in [(0, 0.0), (30, 1.0), (60, 0.2), (90, 0.8), (119, 0.0)]:
        slot0[str(f)] = float(v)

    # Hand IK targets (model-space). Small reachable offsets around front.
    lh = ensure_map(actor, "left_hand_keys")
    rh = ensure_map(actor, "right_hand_keys")
    for f in range(0, duration, 15):
        t = f / max(1, duration - 1)
        swing = 0.08 * math.sin(t * math.pi * 4)
        lh[str(f)] = [0.25 + swing, 1.1 + 0.05 * math.sin(t * math.pi * 2), 0.25]
        rh[str(f)] = [-0.25 - swing, 1.1 - 0.05 * math.sin(t * math.pi * 2), 0.25]

    # Foot target keys (world-space in manifest; this is a simple visible motion demo).
    foot_targets = ensure_map(actor, "foot_target_keys")
    left = ensure_map(foot_targets, "Left")
    right = ensure_map(foot_targets, "Right")
    for f in range(0, duration, 12):
        t = f / max(1, duration - 1)
        step = 0.08 * math.sin(t * math.pi * 4)
        left[str(f)] = [base_pos[0] + 0.08, base_pos[1], base_pos[2] + 0.2 * t + step]
        right[str(f)] = [base_pos[0] - 0.08, base_pos[1], base_pos[2] + 0.2 * t - step]

    save_manifest(project, data)
    print(f"Updated {project / 'scene.re5.json'}")
    print(f"Actor [{idx}] {actor.get('name','<unnamed>')} animated for {duration} frames @ {fps} fps")
    print("Backup: scene.re5.json.bak-demo (first run only)")
    print("Open/reload the project in Rust3D to see the keys.")


if __name__ == "__main__":
    main()
