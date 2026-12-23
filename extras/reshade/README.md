# Scarlett Views (ReShade)

Shows the scene without textures or game lighting, for use with the freecam.
It is a ReShade effect, separate from `Scarlett.asi`, and has not yet been
tried in the game.

1. Install [ReShade](https://reshade.me) on the program that draws the game,
   choosing DirectX 10/11/12 and including the standard effects.
2. Copy `ScarlettViews.fx` into the `reshade-shaders\Shaders` folder it made.
3. Start the game, press **Home** and tick **ScarlettViews**.
4. Choose a view: clay, clay with edges, line drawing, surface normals or depth.

Set **View** to **Depth** first. Nearby things should be dark and distant ones
light. If it is one flat colour, pick another depth buffer on ReShade's
**Add-ons** tab (Generic Depth). If it is upside down or inverted, change
`RESHADE_DEPTH_INPUT_IS_UPSIDE_DOWN` or `RESHADE_DEPTH_INPUT_IS_REVERSED` under
**Edit global preprocessor definitions**.

The effect covers everything drawn before ReShade runs, which may include the
Scarlett menu; turn it off while changing settings if the menu is hidden.
