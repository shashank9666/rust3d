# Original import fixtures

- `triangle.glb`: Embedded indexed triangle with a translated mesh node and base-color factor.
- `triangle.vrm`: A synthetic binary glTF file with a VRM 1.0 extension marker, testing the static-geometry path. It is not a complete humanoid avatar.
- `triangle.fbx`: Hand-authored ASCII FBX 7.4 triangle with a translated mesh node.
- `binary-triangle.fbx`: The same kind of fixture exported by Blender as binary FBX.
- `skinned-animated-panel.fbx`: Original indexed panel, two joints, mixed skin weights, and a named one-second translation/rotation take.
- `skeleton-only-animated.fbx`: The same take without the mesh, testing recognition as a motion source rather than a placeable actor.
- Regenerate both skeletal fixtures with Blender 5.3: `blender --background --factory-startup --python fixtures/import/make-fbx-skin-fixture.py -- fixtures/import/skinned-animated-panel.fbx`.
- `morph-animated-panel.fbx` and `skinned-morph-animated-panel.fbx`: Original two-shape rigid/skinned panels with the same animated weights; the second also has bone motion. Generate with `blender --background --factory-startup --python fixtures/import/make-fbx-morph-fixture.py -- fixtures/import/morph-animated-panel.fbx`.
- `animated-perspective-camera.fbx`: Original parented perspective camera with three authored poses, animated zoom, and known metre clipping planes. Generate with `blender --background --factory-startup --python fixtures/import/make-fbx-camera-fixture.py -- fixtures/import/animated-perspective-camera.fbx`.
- `quad.obj`: An untextured quad with relative (negative) vertex indices.
- `material-panels.glb`: Original two-material regression model with embedded PNG base color, metallic/roughness and normal maps. Its second UV set intentionally reverses the first.

- multi-perspective-cameras.fbx: original Blender scene with two moving/zooming cameras and one still camera on a shared take; regenerate with make-fbx-camera-fixture.py and --multiple after the output path.
- `animated-orthographic-camera.fbx`: Same original camera motion in parallel projection with a 6.4 m width at 16:9. Generate with the camera fixture script and `--orthographic`.
- `animated-orthographic-zoom.fbx`: Original camera with a scalar curve authored on OrthoZoom (6.4, 4.4, 1.0 m width). Regenerate with the camera fixture script and `--ortho-zoom`.
- `multi-take-fbx-camera.fbx`: Original perspective camera with two distinct Blender NLA takes. Generate with the camera fixture script and `--takes`.
