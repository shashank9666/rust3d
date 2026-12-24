# Rigid-body physics

Open an actor's **Details > Physics**. Choose **Static Collider** for a fixed prop or **Simulate** for a moving body. **Off** removes the collider.

- **Legacy Box** preserves the old axis-aligned, translation-only behavior in projects using only legacy bodies.
- **Box**, **Sphere**, and **Capsule** are fitted to the mesh bounds. Selecting any of these opts the scene into the Rapier collision solver. Legacy actors in that scene keep an axis-aligned collision proxy and cannot tumble, but contacts run in the same solver as the new bodies.
- New bodies support mass, bounce, friction and angular impacts against other bodies. A capsule defaults to **Lock Rotation**, useful for keeping a VRM upright. It is a single shape for the whole actor, not a ragdoll or a foot-plant tool.
- Upright visible Landscape is sampled below the body's center, even below zero. Elsewhere **Floor Y** is a fallback. Landscape/floor contacts provide vertical support and bounce, not a full contact manifold or slope-driven torque.
- Play simulates from the frame-zero transform key or authored pose. Pause or scrub to edit without simulation pinning the actor. Export uses the same fixed-step simulation, with intermediate sampling for shutter frames.

Still missing: manually sized or compound colliders, arbitrary mesh collision, joints and ragdolls, VRM spring bones and cloth.
