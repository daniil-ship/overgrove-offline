-- All that the friends service keeps.
CREATE TABLE IF NOT EXISTS people (id TEXT PRIMARY KEY, key TEXT NOT NULL UNIQUE, code TEXT NOT NULL UNIQUE, name TEXT NOT NULL, playing TEXT NOT NULL, seen INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS people_seen ON people (seen);
-- a asked b; ok = 1 once b said yes.
CREATE TABLE IF NOT EXISTS links (a TEXT NOT NULL, b TEXT NOT NULL, ok INTEGER NOT NULL, PRIMARY KEY (a, b));
CREATE INDEX IF NOT EXISTS links_b ON links (b);
CREATE TABLE IF NOT EXISTS invites (a TEXT NOT NULL, b TEXT NOT NULL, code TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (a, b));
CREATE INDEX IF NOT EXISTS invites_b ON invites (b);
CREATE INDEX IF NOT EXISTS invites_at ON invites (at);
