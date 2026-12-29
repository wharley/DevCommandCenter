# DCC brand identity

The Dev Command Center mark is an octopus with a terminal for a face.

The octopus coordinates several agents at once, one arm for each piece of work.
The screen on its face shows a prompt with the cursor lit: it is the window the
agent runs in. That is the product in one picture, so the mark needs nothing
else to explain it.

## Visual principles

- **The screen is the face.** A dark screen with `>_`, a white prompt and a
  light blue cursor. No eyes, mouth, headset or other accessory.
- **One character, simply drawn.** A round head, four visible arms, no text and
  no scenery.
- **Strong at small sizes.** At 32 px the prompt gets thicker and the glow goes;
  at 16 px only the head and its screen remain.
- **Blue continuity.** Electric blue is the ground of the icon, with the octopus
  in white. Without the ground, the octopus itself is blue.
- **Calm depth.** Soft shading and a restrained cursor glow keep the mark
  suitable for a professional developer tool.

## The agent mascot

DCC agents, such as the Reviewer, are shown as a small character with eyes. The
mark and the agents belong to the same family, with separate jobs: the mark
identifies the application and always wears the screen, while a mascot
identifies an agent and its eyes show its state (resting, working, blocked on
the person, result ready).

Do not use an agent's mascot as the application icon, and do not give an agent
the mark's screen. The mascot is drawn in code
([`clay.rs`](../apps/native/src/agent/clay.rs)); shape and colour vary per agent.

## Project mascots: Brazilian fauna

DCC is built in Brazil, and its projects say so. A project that has no icon of
its own gets a small pixel-art animal from Brazilian fauna: capivara (capybara),
tucano (toucan), arara (macaw), mico-leão-dourado (golden lion tamarin), tatu
(armadillo), onça-pintada (jaguar), jabuti (tortoise), boto-cor-de-rosa (pink
river dolphin), sapo (frog) and polvo (octopus, the same animal as the agent
mascot).

- **Identity, not decoration.** The mascot tells projects apart at a glance in
  the sidebar, the composer and the mobile companion. The animal and its colour
  are derived from the project path, so a project looks the same on every
  surface and across reinstalls.
- **Pixel art on a 10×10 grid.** One colour plus a softer tone for details (the
  toucan's beak, the tortoise's shell, the jaguar's spots), with transparent
  eyes and gaps. Keep new animals readable at 12–18 px.
- **Alive only when work is.** Two frames alternate while an agent is running in
  the project; the animal rests otherwise. Respect reduced motion.
- **Amber stays reserved.** The automatic palette never picks amber, which means
  "needs you" across DCC.
- **The person can choose.** The project editor offers any animal, one of the
  neutral symbols, or an uploaded logo (stored as a 64 px PNG).

The art and the identity rules live in one package,
[`packages/mascots`](../packages/mascots/src/index.ts), shared by the desktop
and the mobile web app. These animals identify projects; they are not the
application icon and never replace the mark.

## Asset usage

| Asset | Purpose |
| --- | --- |
| [`docs/assets/dcc-mark.svg`](assets/dcc-mark.svg) | Master of the complete mark with the blue squircle container, used in the documentation |
| [`apps/native/assets/app-icon/`](../apps/native/assets/app-icon/) | The application icon the native app bundles (`icon.icns` for macOS, `icon.png`) |
| [`apps/native/assets/dcc-glyph.svg`](../apps/native/assets/dcc-glyph.svg) | Standalone glyph for compact product UI |

Use the complete mark for application icons, launchers, favicons, and prominent
brand placement. Use the standalone glyph inside DCC when another rounded-square
container would feel redundant.

On iOS and Android the system cuts the icon's shape, so those files carry the
ground to the edge and never the squircle.

Do not replace the screen with eyes, change the proportions, or rely on glow to
make the silhouette legible.

## Regenerating platform icons

After changing the master SVG, export it again as the 512 px `icon.png` and the
`icon.icns` in `apps/native/assets/app-icon/` (the macOS bundle copies
`icon.icns`; build it with `iconutil` from an `.iconset`), and as the Linux PNGs
beside them. The 16 and 32 px sizes have their own simpler drawing: do not scale
the master down to them.

Review at least the 32 px icon, the macOS Dock icon, and the standalone glyph in
the sidebar before accepting a visual change.
