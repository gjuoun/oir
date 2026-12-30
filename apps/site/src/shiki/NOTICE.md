# Shiki theme notice

`bigface-light.json` and `bigface-dark.json` are derived from the Bigface palettes in
[bigface-theme](https://github.com/gjuoun/bigface-theme) (`palette/bigface-light.json` and
`palette/bigface.json`), MITNC-1.0 (MIT + NO CLAUDE) licensed — Copyright (c) 2018-2026 Jun Guo. A
copy of the license is in `../styles/bigface/LICENSE`.

Derivation: each entry in `tokenColors` maps the palette's `syntax` role (comment → neutral-50,
keyword → primary, function → green, string → yellow, number → burntOrange, type → cyan,
constant/parameter → primary-pale, tag/property → primary-light, variable/operator/punctuation → fg)
onto the standard TextMate scopes shiki's built-in grammars emit.

Light-mode contrast tuning: `bigface-light.json` darkens the syntax foregrounds slightly on the
warm recessed code panel (`#f3f3eb`) so every token class meets WCAG AA (>= 4.70:1) instead of
falling below 4.5:1 on tinted paper surfaces. `bigface-dark.json` uses the exact official Bigface
Dark syntax hexes on a recessed panel (`#1f231f`, every token >= 4.86:1).
