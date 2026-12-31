# How unhfs decodes HFS names

HFS stores a name as up to 31 bytes in a Mac OS script encoding. Mac OS
never converts a name: the Finder draws the bytes with the font of the
name's script. That script is in the Finder info (fdScript for files,
frScript for folders, bit 7 set = valid). Without it, the Finder uses
the system script of the Mac it runs on. HFS does not record which
system wrote a name.

So the same disk reads correctly on a Mac set to the right language,
and as gibberish on any other. docs/finder-macos9-cyberdog-readmes.png
shows Mac OS 9.1 (Roman) showing the Chinese, Russian, Polish and
Turkish Read Me names on the Dutch Mac OS 7.6 CD as MacRoman.

unhfs does what the Finder does first, then guesses, in this order:

1. The Finder info names a script that has a table: use it.
2. The name is ASCII: use it as is.
3. `--encoding NAME` was given: use NAME. If the bytes are not valid
   in NAME, use MacRoman. No guessing.
4. The volume script, if any, reads cleanly with a score above 0.
   The volume script is the script flagged in more than half of all
   flagged names on the volume (Roman does not count). It stands in for
   the system script of the Mac that wrote the disk.
5. MacRoman reads cleanly: MacRoman.
6. The best clean reading among the candidates below; a tie goes to
   the earlier one.
7. Nothing reads cleanly: MacRoman.

Candidates, in order: Central European, Turkish, Icelandic, Croatian,
Romanian, UTF-8, Japanese, Traditional Chinese, Simplified Chinese,
Korean, Arabic, Farsi, Hebrew, Thai, Greek, Cyrillic.

## Clean

A reading is not clean if any of these hold:

- it has a control character, or a character outside ASCII, the
  candidate's letters and the shared punctuation list (NBSP ¡ ¢ £ ¥ § ©
  ª « ® ° ± µ ¶ · º » ¿ ƒ – — ‘ ’ “ ” † • … ‰ ‹ › € ™ ∆ and the Apple
  logo U+F8FF);
- for MacRoman: it has one of ¤ ¨ ¬ ¯ ´ ¸ ı ˆ ˇ ˘ ˙ ˚ ˛ ˜ ˝ Ω π ‡ ‚ „ ⁄
  ∂ ∏ ∑ √ ∞ ∫ ≈ ≠ ≤ ≥ ◊ ﬁ ﬂ, which only appear when other bytes are read
  as MacRoman;
- shared punctuation other than ’ ‘ · or NBSP sits between two letters;
- a non-ASCII uppercase letter follows a lowercase one;
- a Cyrillic, Greek, Arabic, Hebrew or Thai letter touches an ASCII
  letter;
- it has Hebrew points, Arabic harakat or tatweel (not used in names);
- Greek final sigma ς is followed by a letter;
- a Greek or Cyrillic word of 3 or more letters has no vowel;
- a double-byte character whose second byte is an ASCII letter sits
  between two ASCII letters (a Latin word cut apart).

## Score

- Latin candidates: 1 per non-ASCII letter.
- UTF-8: 2 per non-ASCII character.
- CJK: per double-byte character, 2 if its code is in the encoding's
  common block (kana and level-1 kanji, Big5 level 1, GB2312 level 1,
  KS X 1001 Hangul), else 1; 2 more if it is in the encoding's list of
  frequent characters. Korean and GB2312 bytes overlap, and the lists
  tell them apart.
- Others: 1 per letter of the script.

## Unix names

After decoding:

- '/' becomes U+2215 (∕);
- an empty name, "." and ".." become "__";
- within a folder, names are made unique in catalog order: a taken name
  gets "~2", "~3" and so on. A file with a resource fork also takes
  "%NAME", where its resource fork goes.

The JSON files keep the exact bytes in `name_hex` and the name as the
Mac shows it (with '/' kept) in `filename` and `hfs_path`.

## Known limits

- Roman region variants (Icelandic, Turkish, Croatian, Romanian, Central
  European) put different letters on the same bytes. When the MacRoman
  reading looks clean ("Școală" reads as "Øcoalæ") or two variants both
  look clean ("Þjóðhátíð" reads as Turkish), the guess is wrong. Their
  Finder info cannot flag them either: they share the Roman script
  code. Use `--encoding`.
- A short CJK name can read cleanly as MacRoman ("子" is "éq") and then
  stays MacRoman, unless the volume script says otherwise.
- Symbol and Dingbats are fonts, not scripts: only `--encoding` uses
  them.

The C reference (reference/src/macroman.c) and the Rust version
(src/names.rs) implement these rules the same way; tests/ checks it.
