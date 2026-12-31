# Rigid-body physics

Open an actor's **Details > Physics**. Choose **Static Collider** for a fixed prop or **Simulate** for a moving body. **Off** removes the collider.

- **Legacy Box** preserves the old axis-aligned, translation-only behavior in projects using only legacy bodies.
- **Box**, **Sphere**, and **Capsule** are fitted to the mesh bounds. Selecting any of these opts the scene into the Rapier collision solver. Legacy actors in that scene keep an axis-aligned collision proxy and cannot tumble, but contacts run in the same solver as the new bodies.
- New bodies support mass, bounce, friction and angular impacts against other bodies. A capsule defaults to **Lock Rotation**, useful for keeping a VRM upright. It is a single shape for the whole actor, not a ragdoll or a foot-plant tool.
- Upright visible Landscape is sampled below the body's center, even below zero. Elsewhere **Floor Y** is a fallback. Landscape/floor contacts provide vertical support and bounce, not a full contact manifold or slope-driven torque.
- Play simulates from the frame-zero transform key or authored pose. Pause or scrub to edit without simulation pinning the actor. Export uses the same fixed-step simulation, with intermediate sampling for shutter frames.

Still missing: manually sized or compound colliders, arbitrary mesh collision, joints and ragdolls, VRM spring bones and cloth.

## Impact dents (optional)

For a moving prop with detailed geometry, choose **Details > Physics > Simulate**, set
**Collider** to **Box**, **Sphere** or **Capsule**, and enable **Impact dents**.
Give the prop an initial velocity and place a second physics body in its path. A **Static
Collider** works as the obstacle. Play from before the hit. The same impact is evaluated
in movie export. The saved project stores the option, not a modified mesh: rewind before
the hit to remove the dent, or pause to see the original placement and shape.

This is a visual response to a collision, not a soft-body simulation. The normal impulse
divided by the prop's mass must exceed 2 scene units/second in a physics step. Stronger hits
push nearby vertices farther inward. Contact points in one manifold contribute to a single
impulse-weighted location. Only the first eight qualifying dents are retained per body;
the sum of their depths cannot exceed 22% of the smallest fitted dimension or 0.42 scene
units, whichever is smaller. Different actors sharing one mesh can dent independently.

- The option is off by default. Use unskinned, non-landscape meshes with at most 240,000
  expanded triangle vertices (80,000 triangles). A flat panel with no vertices near the
  contact may show no visible damage. The brush follows the collision proxy, not individual
  material panels; nearby trim may bend too.
- No dents from the built-in height-sampled floor, keyframed overlaps, character controllers,
  gameplay collisions or Legacy Box motion. Place a static physics prop for a hard landing.
- Dents do not change the solver shape, trajectory, collision queries, authored mesh, baked
  lighting or static model export. No metal tearing, detached parts or internal crumple physics.
- Reference: [Epic's Chaos Fields guide](https://dev.epicgames.com/documentation/en-us/unreal-engine/chaos-fields-user-guide-in-unreal-engine).
  This uses a local vertex warp, not Chaos fracture or a geometry collection.
