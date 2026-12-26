#!/usr/bin/env python3
"""Build the package `es-words` (SPEC 3.4, 17.3) from a FrequencyWords list and the two Spanish wty dictionaries.

    build-word-list.py es_50k.txt wty-es-en.zip wty-es-es.zip OUT_DIR

Nothing is downloaded. The same input gives the same zip, byte for byte (with the same zlib). Prints what was left out, the size and the sha256.
"""
import hashlib
import json
import re
import sys
import zipfile
from pathlib import Path

VERSION = "1"
WORD = re.compile(r"[a-záéíóúüñ]+")
LICENSE = """\
Spanish words by how often they occur in film subtitles
========================================================

words.txt is licensed under the Creative Commons Attribution-ShareAlike 4.0 International License (CC BY-SA 4.0):
https://creativecommons.org/licenses/by-sa/4.0/
Full text: https://creativecommons.org/licenses/by-sa/4.0/legalcode

It is an adapted version of
  "FrequencyWords", 2018, Spanish, es_50k.txt, by Hermit Dave
  https://github.com/hermitdave/FrequencyWords
  content licensed under CC BY-SA 4.0 (link above),
which was made from the OpenSubtitles2018 corpus
  https://opus.nlpl.eu/OpenSubtitles2018.php
  http://www.opensubtitles.org/

Changes made for Alstroemeria: words were left out, {dropped} of {total}: entries that are no Spanish word by their letters,
single letters beyond the 100 most common words, letters drawn out (nooo), and words that neither the Spanish-English nor the Spanish
Wiktionary has as an ordinary word (most names, foreign words and misspellings). Order, spelling and counts of the
others, {kept} words, are as in the original.

Which words to leave out was looked up in dictionaries made from Wiktionary by "wty" (https://github.com/yomidevs/wiktionary-to-yomitan)
and Kaikki (https://kaikki.org/); Wiktionary's text is by its contributors, under CC BY-SA 4.0. None of it is in this package.

If you share words.txt or a changed version of it, you must give the credit above, say what you changed, and use the same licence.
The material is offered as it is, without warranties. Hermit Dave, OpenSubtitles, OPUS and Wiktionary do not endorse Alstroemeria.
"""


def entries(path):
    """Every (term, tags) of a Yomitan dictionary."""
    with zipfile.ZipFile(path) as z:
        for name in z.namelist():
            if name.startswith("term_bank_"):
                for row in json.loads(z.read(name)):
                    yield row[0], row[2] or ""


def main():
    source, es_en, es_es, out = sys.argv[1:]
    ordinary, main_words, names = set(), set(), set()
    for path in (es_en, es_es):
        for term, tags in entries(path):
            if term == term.lower():
                ordinary.add(term)
                if path == es_en:
                    main_words.add(term)
            elif "name" in tags.split():
                names.add(term.lower())

    lines = [l.split() for l in Path(source).read_text(encoding="utf-8").splitlines() if l.strip()]
    kept, dropped = [], {"letters": 0, "not in Wiktionary": 0, "names": 0}
    for i, (word, count) in enumerate(lines):
        if not WORD.fullmatch(word) or re.search(r"(.)\1\1", word) or (len(word) == 1 and i >= 100):
            dropped["letters"] += 1
        elif word not in ordinary:
            dropped["not in Wiktionary"] += 1
        elif word in names and word not in main_words:
            # A name first of all: juan is an ordinary word only as Argentine slang.
            dropped["names"] += 1
        else:
            kept.append(f"{word} {int(count)}\n")

    files = {
        "LICENSE.txt": LICENSE.format(dropped=f"{len(lines) - len(kept):,}", total=f"{len(lines):,}", kept=f"{len(kept):,}"),
        "langdata.json": json.dumps({"id": "es-words", "engine": "words", "version": VERSION, "files": ["words.txt"]}) + "\n",
        "words.txt": "".join(kept),
    }
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    target = out / f"langdata-es-words-{VERSION}.zip"
    with zipfile.ZipFile(target, "w") as z:
        for name, text in files.items():
            (out / name).write_text(text, encoding="utf-8", newline="\n")
            info = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            info.compress_type, info.create_system, info.external_attr = zipfile.ZIP_DEFLATED, 3, 0o644 << 16
            z.writestr(info, text.encode(), compresslevel=9)
    data = target.read_bytes()
    print(f"kept {len(kept)}, left out {dropped}\n{target.name}: {len(data)} bytes, sha256 {hashlib.sha256(data).hexdigest()}")


main()
