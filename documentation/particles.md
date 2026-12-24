# Particle emitters

In the editor, add a **Particle Emitter**, select it, and open **Details > Emission**. Move or rotate the emitter to change where and how it launches particles. Preview the result with Sequencer Play or by scrubbing.

- **Rate / sec** uses continuous emission when **Burst Count** is 0. Use **Start** to delay emission and **Duration** to stop it; zero duration emits continuously. Particles already born stay until their lifetime expires.
- **Burst Count** above 0 emits that many particles once, at **Start**, ignoring Rate and Duration. For another burst later, add a separate emitter. The limit is 192 live particles per emitter.
- **Collide with Floor Plane** reflects particle centers at a fixed world-space **Floor Y**. **Floor Bounce** is the fraction of vertical speed retained at impact: 0 stops downward motion at the plane and 1 preserves it. Horizontal motion is unaffected. Emitter motion only changes where new particles are born.
- Use **Speed**, **Spread**, **Gravity**, **Lifetime**, **Size**, **Color**, and **Seed** to shape the effect. Reopening the project preserves these values.

The viewport and movie renderer evaluate the same seeded particles at the requested time. Revisiting a time does not require replaying every previous frame. The optional plane is not a terrain, mesh, or rigid-body collision query; particle sprites may visually overlap it at contact. This does not add mesh particles, ribbons, a graph editor, or collision events.
