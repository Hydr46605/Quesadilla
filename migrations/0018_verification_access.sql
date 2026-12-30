-- Existing approvals cover only a marker role with no permissions or rules.
ALTER TABLE verification_roles ADD COLUMN approved_access TEXT NOT NULL DEFAULT '';
