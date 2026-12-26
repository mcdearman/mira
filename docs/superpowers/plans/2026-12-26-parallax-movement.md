# Parallax movement, jet-pack and stairs: plan

**Goal:** a traveller who moves like a person, jumps, flies with a jet-pack and climbs a stair to
something worth seeing, with no seams crawling in the ship.

**Spec:** `docs/superpowers/specs/2026-12-26-parallax-movement.md`

**Limits:** the design stays original; the ship is no slower to draw than before; feet that bear
don't slide (2 cm); everything made by code.

**Review focus:** walking off the gallery's edge or a step; flying into the orrery, the hull or the
ceiling of the doorway; landing on stones, on the case, on water; the pack lit in the doorway; keys
held through a voyage or at the desk.

- [ ] 1. `gait.rs`: people's curves and `Gait::at(phase)`; tests: peaks within 4° of the table.
- [ ] 2. `motion.rs`: `Traveller` moved out of `traveller.rs`: springs, start, stop, turn, feet by
      curve; tests: feet still while they bear, knee and hip curves within limits, no joint quicker
      than 1200° a second, stop within 0.8 m from a walk.
- [ ] 3. Jump, fall, land, pack; tests: height of a jump, soft and hard landings, lands on what is
      under, never through the floor.
- [ ] 4. The pack itself, its flame, light, dust and sound; keys and hints.
- [ ] 5. The stair, the gallery to walk on and the lookout at its end; tests: one can walk from the
      deck to the lookout and back, and falls nowhere.
- [ ] 6. Fidget checks in every part of the hall and outdoors; textures and light.
- [ ] 7. Measure, builds, pictures, docs.
