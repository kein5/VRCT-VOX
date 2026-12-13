# Noto Sans JP typeface

Noto Sans JP is the bundled Japanese UI typeface for the CPUI desktop interface.
It is licensed under the SIL Open Font License, Version 1.1, Copyright 2014-2021
Adobe (http://www.adobe.com/), with Reserved Font Name 'Source'. `OFL.txt` is
the license text from the Google Fonts repository (`ofl/notosansjp/OFL.txt`) at
commit `66a36c8c94b1a5d992ee4e7f392fccfe4945767c`, unmodified.

## Bundled file

| Field | Value |
|---|---|
| File | `fonts/NotoSansJP[wght].ttf` (external file placement; not embedded in executables) |
| Typeface | Noto Sans JP (variable font, `wght` axis 100–900) |
| Version | `2.004-H2` (`Version 2.004-H2;hotconv 1.0.118;makeotfexe 2.5.65603`) |
| Size | `9,589,900` bytes (9.15 MiB) |
| SHA-256 | `c2f3b4d463500a2ddcd3849cded1fceeb9fd6d1c32e6cbecd568453ba50fc68f` |
| License | SIL Open Font License 1.1 (unmodified; full text in `OFL.txt`) |
| Source | [google/fonts `ofl/notosansjp/NotoSansJP[wght].ttf`](https://github.com/google/fonts/blob/66a36c8c94b1a5d992ee4e7f392fccfe4945767c/ofl/notosansjp/NotoSansJP%5Bwght%5D.ttf) (upstream [notofonts/noto-cjk](https://github.com/notofonts/noto-cjk) tag `Sans2.004`, commit `523d033d6cb47f4a80c58a35753646f5c3608a78`) |

## Distribution note

The font file is kept unmodified as an external file under `fonts/`. From
0.9.0-beta.1 the release packages hold the CPUI app (`astarot-app`, installed
as `astarot`). Windows builds set `ASTAROT_INCLUDE_CPUI_FONTS=1` and Linux
release builds pass `--include-cpui-fonts`. `tools/app_resources.py` stages the font into
`_internal/fonts/` alongside `_internal/licenses/noto-sans-jp/` (`OFL.txt` and
`NOTICE.md`). On Windows it is in the ZIP, which the NSIS installer downloads;
on Linux in the `tar.gz`, the AppImage, the deb and the rpm. The Tauri packages
up to 0.8.x did not bundle it.
