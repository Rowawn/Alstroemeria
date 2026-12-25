-- Order of dictionaries in results (SPEC §7). Derived on each device from the synced setting `dictionaries.order`;
-- dictionaries the setting doesn't mention come last, in import order.
ALTER TABLE local_dict_dicts ADD COLUMN position INTEGER NOT NULL DEFAULT 1000000;
