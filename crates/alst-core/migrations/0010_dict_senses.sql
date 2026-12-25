-- Clean senses and dictionary forms (M12, SPEC §7). Device-local.
-- `data`: what an entry has besides its senses, as JSON (alst-dict `entry.rs`); '' when there is nothing.
ALTER TABLE local_dict_entries ADD COLUMN data TEXT NOT NULL DEFAULT '';
-- The importer version an index was built with. Older ones are built again from the stored archive.
ALTER TABLE local_dict_dicts ADD COLUMN format INTEGER NOT NULL DEFAULT 0;
-- The language the definitions are in, from the archive; '' if it doesn't say.
ALTER TABLE local_dict_dicts ADD COLUMN target_language TEXT NOT NULL DEFAULT '';
-- 1 while entries are being written, 2 when they are to be removed. Such a dictionary is not used.
ALTER TABLE local_dict_dicts ADD COLUMN building INTEGER NOT NULL DEFAULT 0;
