CREATE TABLE IF NOT EXISTS invitations (
 id TEXT PRIMARY KEY, active_key TEXT UNIQUE,
 kind TEXT NOT NULL, ref TEXT NOT NULL, email TEXT NOT NULL, phone TEXT NOT NULL,
 message TEXT NOT NULL, consent TEXT NOT NULL,
 sha256 TEXT NOT NULL, pdf BLOB NOT NULL,
 created INTEGER NOT NULL, expires INTEGER NOT NULL, simulation INTEGER NOT NULL,
 revoked INTEGER, mail_state TEXT NOT NULL DEFAULT 'none', mailed INTEGER,
 otp_hash TEXT, otp_nonce TEXT, test_code TEXT, requested INTEGER, otp_expires INTEGER,
 attempts INTEGER NOT NULL DEFAULT 0, sends INTEGER NOT NULL DEFAULT 0,
 session_hash TEXT, session_expires INTEGER, verified INTEGER,
 signed_at INTEGER, receipt TEXT, signed_pdf BLOB
);
CREATE INDEX IF NOT EXISTS idx_mode_date ON invitations(simulation,created DESC);
CREATE TABLE IF NOT EXISTS events (
 seq INTEGER PRIMARY KEY AUTOINCREMENT, invitation_id TEXT NOT NULL REFERENCES invitations(id),
 at INTEGER NOT NULL, action TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_events ON events(invitation_id,seq);
CREATE TABLE IF NOT EXISTS dispatch_limits (
 scope TEXT NOT NULL, day INTEGER NOT NULL, count INTEGER NOT NULL,
 PRIMARY KEY(scope,day)
);
CREATE TABLE IF NOT EXISTS invitation_terms (
 invitation_id TEXT PRIMARY KEY REFERENCES invitations(id),
 pdf BLOB NOT NULL, sha256 TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS confirmations (
 invitation_id TEXT PRIMARY KEY REFERENCES invitations(id),
 state TEXT NOT NULL, updated INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS pending_phones (
 invitation_id TEXT PRIMARY KEY REFERENCES invitations(id) ON DELETE CASCADE,
 phone TEXT NOT NULL
);
