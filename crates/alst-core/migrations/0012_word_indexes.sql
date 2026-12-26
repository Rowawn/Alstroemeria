-- The forms of a word are found by the concept they share, and a word by the lemma it was given. Without these, SQLite reads every word
-- each time. Most words have neither, so only those that do are listed; that also keeps SQLite from walking through all the others.
CREATE INDEX terms_concept ON terms(concept_id) WHERE concept_id IS NOT NULL;
CREATE INDEX terms_lemma ON terms(language, lower(lemma)) WHERE lower(lemma) IS NOT NULL;
CREATE INDEX notes_concept ON notes(concept_id) WHERE concept_id IS NOT NULL;
