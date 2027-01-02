-- Whom a company sells to, and by when a deal should be won. Section 115 of
-- docs/ARCHITECTURE.md.

CREATE TABLE sales_contacts (
    workspace_id bigint NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    id bigint NOT NULL CHECK (id > 0 AND id < 36028797018963968),
    -- As long as in `limits` of the protocol.
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    client text NOT NULL DEFAULT '' CHECK (char_length(client) <= 80),
    job text NOT NULL DEFAULT '' CHECK (char_length(job) <= 80),
    phone text NOT NULL DEFAULT '' CHECK (char_length(phone) <= 40),
    email text NOT NULL DEFAULT '' CHECK (char_length(email) <= 200),
    deleted_at timestamptz,
    PRIMARY KEY (workspace_id, id)
);

CREATE INDEX sales_contacts_deleted ON sales_contacts (workspace_id, deleted_at)
    WHERE deleted_at IS NOT NULL;

ALTER TABLE deals
    -- Also a deleted one, which can return.
    ADD COLUMN contact_id bigint,
    -- As `Day` of the protocol counts them.
    ADD COLUMN due_on integer CHECK (due_on BETWEEN 0 AND 100000),
    ADD CONSTRAINT deals_contact FOREIGN KEY (workspace_id, contact_id)
        REFERENCES sales_contacts (workspace_id, id) ON DELETE SET NULL (contact_id);

-- Finds the deals of a contact that is forgotten.
CREATE INDEX deals_with_a_contact ON deals (workspace_id, contact_id)
    WHERE contact_id IS NOT NULL;

-- What deals say about whom to speak to becomes a contact, once for each client,
-- whatever the capitals. Its ID is that of one of the deals, which is as good as any.
INSERT INTO sales_contacts (workspace_id, id, client, name)
SELECT DISTINCT ON (workspace_id, folded(client), folded(contact))
    workspace_id, id, client, contact
FROM deals WHERE contact <> '' AND deleted_at IS NULL
ORDER BY workspace_id, folded(client), folded(contact), id;

UPDATE deals d SET contact_id = c.id, contact = ''
FROM sales_contacts c
WHERE c.workspace_id = d.workspace_id AND folded(c.client) = folded(d.client)
    AND folded(c.name) = folded(d.contact) AND d.contact <> '' AND d.deleted_at IS NULL;
