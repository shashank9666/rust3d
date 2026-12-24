# VRM spring bones

Select a spring-enabled VRM 1.0 avatar and open **Details → Skeletal Animation → Enable Spring Bones**. The toggle saves per actor and starts off for existing projects. Models with no supported spring links do not show the toggle.

Rust3D reads the model's authored joint chains, stiffness, drag, gravity and supported ancestor centers from [VRM 1.0 SpringBone](https://github.com/vrm-c/vrm-specification/tree/master/specification/VRMC_springBone-1.0). Play or scrub a body or head motion to see hair/accessory follow-through. The same bounded timeline replay evaluates in the viewport and movie rendering, including fractional shutter frames; jumping around the timeline does not leave behind stale simulation state.

This is model-space secondary motion. It uses the most recent 0.3 seconds of clip and keyed body offsets, so it does not reproduce long-running simulation history or inertia from moving the entire actor. VRM 0.x data, collision groups, non-ancestor centers, hard body collision, wind, and cloth are not supported. Switch it off if the model relies on spring colliders to keep hair or cloth from intersecting the body.
