# Shiki theme notice

`bigface-light.json` is derived from the Bigface Light palette in
[bigface-theme](https://github.com/gjuoun/bigface-theme) (`palette/bigface-light.json`), MITNC-1.0 (MIT + NO CLAUDE) licensed — Copyright (c) 2018-2026 Jun Guo. A copy of the license is in
`../styles/bigface/LICENSE`.

Derivation: `colors` take the palette's `bg` and `fg`; each entry in `tokenColors` maps the
palette's `syntax` role (comment → neutral-50, keyword → primary, function → green, string →
yellow, number → burntOrange, type → cyan, constant/parameter → primary-pale, tag →
primary-light, variable/operator/punctuation → fg) onto the standard TextMate scopes shiki's
built-in grammars emit.
