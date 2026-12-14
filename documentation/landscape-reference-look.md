# Landscape reference look

New Landscape projects start with a neutral checker-grid material, a
terrain-focused camera, and a lightly cloudy daylight setup. The pattern
is filtered by pixel footprint so distant checks converge to their average.
In Landscape Manage, switch **Neutral Grid Material** off to see the
procedural natural surface and paint colors. This setting affects the
render material, not sculpting, physics, or exported heightmap data.

Existing scenes keep their authored terrain material choice. The shared
sky/cloud shader uses a directional sunset tint and removes direct sun
below the horizon; scenes with authored atmospheres can therefore render
differently at dusk. This is a bounded atmosphere model, not a full
spectral simulation or a full cloud-shadow system.
