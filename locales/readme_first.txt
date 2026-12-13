Thank you for considering contributing to ASTAROT's UI translations.
If you want to edit a language:
- If it already exists: edit the corresponding [xx].yml file.
- If it doesn’t exist: please open a GitHub issue or contact us through another channel. (If you know how to add a new language yourself, feel free to do so! Sorry for the complicated structure...)

Keep the same keys and the same {{variables}} in every file. `python tools/dev.py check`
(tools/text-gates/src/source.rs) reports a key one language lacks, an empty value or a variable
that differs.

Languages currently supported:
- en: English
- ja: 日本語

Korean and Chinese (ko, zh-Hant, zh-Hans) were removed in 0.2.0: they had fallen behind
and many lines showed in English. Translation to and from those languages is unchanged.

Last updated: 2026/11