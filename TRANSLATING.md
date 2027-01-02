# Translating Overgrove

Each language is one file, `lang/<code>.json`: the English on the left, your language on the right.

- Write the way a friendly, calm app talks. Short and plain. Use the words Minecraft itself uses in your language.
- Don't translate names: Overgrove, Minecraft, Mojang, Microsoft, Modrinth, Fabric, Forge, Horizon, Java, Discord.
- `{0}`, `{1}` stand for values. Keep every one (you may move them); otherwise the line is ignored.
- Singular and plural are separate lines ("1 mod", "{0} mods").
- A line you leave out is shown in English. Buttons are narrow, so prefer the shorter word.

To change something, edit the file and open a pull request. The owner of Overgrove reviews and approves it.
If you would like to be credited, add your name to `lang/people.json` in the same pull request; it appears in Settings, About.

For a new language: copy `lang/en.json` (made by `python lang/extract.py`), translate it, and add the code to
`lang/index.json` with the language's own name and the per cent people have checked. Codes in use:
vi, zh-Hans, zh-Hant, ja, ko, es, pt-BR, pt-PT, fr, de, it, nl, pl, ru, uk, tr, id, th, hi, cs, sv, nb, da, fi,
hu, ro, el, bg, sk, hr, sr, sl, lt, lv, et, ms, fil, ca. Right-to-left languages are not supported yet.
Update the test in `src/lang.rs` that lists the offered codes.
