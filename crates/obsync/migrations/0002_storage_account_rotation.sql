-- Storage account rotation by replacement (docs/05 §7.2).
ALTER TABLE storage_accounts ADD COLUMN state TEXT NOT NULL DEFAULT 'active'
  CHECK (state IN ('active', 'pending', 'retiring'));
ALTER TABLE storage_accounts ADD COLUMN replaces TEXT;
ALTER TABLE storage_accounts ADD COLUMN retire_after INTEGER;
