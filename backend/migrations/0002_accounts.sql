-- Signing in, sessions that end, and invitations. docs/ARCHITECTURE.md explains
-- them from section 13 on.
--
-- In clear stand only the addresses of accounts, which prove who someone is, and
-- of invitations, which managers see. Everything else about a person who asks is
-- a keyed hash (HMAC-SHA256 with INUPM_SECRET), and every secret that opens
-- something is the SHA-256 of 32 random bytes.

CREATE DOMAIN email_address AS text CHECK (
    VALUE = lower(VALUE) AND char_length(VALUE) <= 254 AND VALUE ~ '^[^@[:space:]]+@[^@[:space:]]+$'
);

CREATE DOMAIN hash AS bytea CHECK (octet_length(VALUE) = 32);

ALTER TABLE accounts
    ADD COLUMN email email_address UNIQUE,
    -- The `sub` of Google. It stays when the address at Google changes.
    ADD COLUMN google_sub text UNIQUE CHECK (char_length(google_sub) BETWEEN 1 AND 255),
    -- What this person was called last, to propose it for the next workspace.
    ADD COLUMN name text CHECK (name <> ''),
    ADD CHECK (google_sub IS NULL OR email IS NOT NULL);

-- Counted from signing in and never made longer, because that would record when
-- someone was last active.
ALTER TABLE sessions
    ADD COLUMN expires_at timestamptz NOT NULL DEFAULT now() + interval '180 days',
    ADD CHECK (expires_at > created_at);

-- One attempt to sign in with a code. A code that is sent again replaces the one
-- before and keeps the count.
CREATE TABLE sign_in_attempts (
    -- Of the secret that only the application has.
    secret_hash hash PRIMARY KEY,
    -- Keyed. The application says the address again with the code.
    email_mac hash NOT NULL,
    -- Keyed, over the secret and the code, so the table alone tells nothing.
    code_mac hash NOT NULL,
    sent_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL DEFAULT now() + interval '10 minutes',
    wrong_tries smallint NOT NULL DEFAULT 0 CHECK (wrong_tries BETWEEN 0 AND 5),
    used_at timestamptz,
    CHECK (expires_at > sent_at),
    CHECK (used_at IS NULL OR wrong_tries < 5)
);

CREATE INDEX sign_in_attempts_by_end ON sign_in_attempts (expires_at);

-- One attempt to sign in with Google: asked, then answered by Google once, then
-- finished by the application once.
CREATE TABLE google_attempts (
    -- Nonce and PKCE verifier are derived from the state, so they are nowhere.
    state_hash hash PRIMARY KEY,
    -- Where the application waits on its own computer.
    port integer NOT NULL CHECK (port BETWEEN 1024 AND 65535),
    tag bytea NOT NULL CHECK (octet_length(tag) = 16),
    verifier_hash hash NOT NULL,
    expires_at timestamptz NOT NULL DEFAULT now() + interval '10 minutes',
    -- Google answered, whatever it said.
    answered_at timestamptz,
    account_id bigint REFERENCES accounts (id) ON DELETE CASCADE,
    code_hash hash UNIQUE,
    finished_at timestamptz,
    CHECK ((account_id IS NULL) = (code_hash IS NULL)),
    CHECK (code_hash IS NULL OR answered_at IS NOT NULL),
    CHECK (finished_at IS NULL OR code_hash IS NOT NULL)
);

CREATE INDEX google_attempts_by_end ON google_attempts (expires_at);

-- How often something happened on a day in UTC. The limits are in the code.
CREATE TABLE daily_counts (
    day date NOT NULL,
    kind text NOT NULL CHECK (kind IN (
        'code_pair', 'code_address', 'code_ip', 'code_total', 'google_ip', 'google_total',
        'invite_address', 'invite_account', 'invite_workspace', 'invite_total', 'workspace_account'
    )),
    -- Keyed, of whatever the kind counts. Of nothing for a total.
    of_mac hash NOT NULL,
    count integer NOT NULL CHECK (count > 0),
    PRIMARY KEY (day, kind, of_mac)
);

-- Lets the application ask again after a lost answer without making a second one.
ALTER TABLE workspaces
    ADD COLUMN founder_id bigint REFERENCES accounts (id),
    ADD COLUMN founding_key bytea CHECK (octet_length(founding_key) = 16),
    ADD CHECK ((founder_id IS NULL) = (founding_key IS NULL)),
    ADD UNIQUE (founder_id, founding_key);

CREATE TABLE invitations (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint GENERATED ALWAYS AS IDENTITY (MAXVALUE 1099511627775) UNIQUE,
    email email_address NOT NULL,
    access text NOT NULL CHECK (access IN ('admin', 'member', 'guest')),
    -- The one channel of a guest.
    conversation_id bigint,
    invited_by bigint NOT NULL,
    token_hash hash NOT NULL UNIQUE,
    -- Of the mail, for sending it again.
    language text NOT NULL DEFAULT 'id' CHECK (language IN ('id', 'en')),
    created_at timestamptz NOT NULL DEFAULT now(),
    sent_at timestamptz NOT NULL DEFAULT now(),
    is_mailed boolean NOT NULL DEFAULT false,
    expires_at timestamptz NOT NULL DEFAULT now() + interval '14 days',
    -- Without one it waits, also after its time.
    outcome text CHECK (outcome IN ('accepted', 'declined', 'withdrawn', 'replaced')),
    ended_at timestamptz,
    accepted_by bigint,
    PRIMARY KEY (workspace_id, id),
    CHECK (expires_at > sent_at),
    CHECK ((access = 'guest') = (conversation_id IS NOT NULL)),
    CHECK ((outcome IS NULL) = (ended_at IS NULL)),
    CHECK ((outcome IS NOT DISTINCT FROM 'accepted') = (accepted_by IS NOT NULL)),
    FOREIGN KEY (workspace_id, conversation_id) REFERENCES conversations (workspace_id, id),
    FOREIGN KEY (workspace_id, invited_by) REFERENCES members (workspace_id, id),
    FOREIGN KEY (workspace_id, accepted_by) REFERENCES members (workspace_id, id)
);

CREATE UNIQUE INDEX one_waiting_invitation ON invitations (workspace_id, email)
    WHERE outcome IS NULL;
CREATE INDEX invitations_for_address ON invitations (email) WHERE outcome IS NULL;

-- At most one for each workspace. Without a row it is off.
CREATE TABLE invitation_links (
    workspace_id bigint PRIMARY KEY REFERENCES workspaces (id) ON DELETE CASCADE,
    -- The token is a keyed hash of this, so managers can be shown it again while
    -- a stolen backup opens no workspace.
    nonce bytea NOT NULL CHECK (octet_length(nonce) = 32),
    token_hash hash NOT NULL UNIQUE,
    made_by bigint NOT NULL,
    expires_at timestamptz NOT NULL DEFAULT now() + interval '14 days',
    FOREIGN KEY (workspace_id, made_by) REFERENCES members (workspace_id, id)
);

-- The code keeps the last owner under the lock of the workspace. This holds even
-- if something goes around it: it takes the same lock, and looks at the end of
-- the transaction, so handing over in either order works.
CREATE FUNCTION keep_an_owner() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM 1 FROM workspace_counters WHERE workspace_id = OLD.workspace_id FOR UPDATE;
    IF EXISTS (SELECT 1 FROM workspaces WHERE id = OLD.workspace_id)
        AND NOT EXISTS (
            SELECT 1 FROM members
            WHERE workspace_id = OLD.workspace_id AND access = 'owner' AND is_active
        )
    THEN
        RAISE EXCEPTION 'a workspace keeps an owner'
            USING ERRCODE = 'check_violation', CONSTRAINT = 'keep_an_owner';
    END IF;
    RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER keep_an_owner
    AFTER UPDATE OF access, is_active ON members
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW
    WHEN (OLD.access = 'owner' AND OLD.is_active AND NOT (NEW.access = 'owner' AND NEW.is_active))
    EXECUTE FUNCTION keep_an_owner();

CREATE CONSTRAINT TRIGGER keep_an_owner_there
    AFTER DELETE ON members
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW
    WHEN (OLD.access = 'owner' AND OLD.is_active)
    EXECUTE FUNCTION keep_an_owner();
