-- Every stored row states what its payload is: the content type it is written
-- in and the revision of the declaration's wire shape it is written at. A
-- snapshot row also states the path of the snapshot value it holds. A reader
-- compares these with the declaration it reads into before it decodes a
-- payload, which is what tells a row of another format or of an older or newer
-- revision apart from corrupt bytes; and a reader in any language can choose a
-- decoder from the two columns alone.
--
-- The columns are required and have no default. A default would state a format
-- or a revision on behalf of a writer that never stated one, and a reader
-- trusting it would hand bytes to a decoder they were not written for. As a
-- consequence this migration fails on a table that already holds rows.
--
-- Backfill before upgrading a database whose tables hold rows:
--
-- 1. Move the journal's rows aside (into a table of your own) and empty
--    `nitinol_journal`. Empty `nitinol_snapshot` too: a snapshot is a cache,
--    and the aggregates replay from their events.
-- 2. Run the migration.
-- 3. Put the journal's rows back, filling `content_type` and `revision`
--    `event_type` by `event_type`: the content type that event's codec writes
--    in and the revision its declaration is at. Keep every other column as it
--    was, `global_sequence` included.
--
-- A row whose format nobody can state gets `application/octet-stream` and
-- revision 1. Reading it then stops with a content type mismatch rather than
-- decoding bytes under a guess.
--
-- The index serves the question "which revisions of which event types does the
-- journal hold", asked per event type. The collation is `C` for the same reason
-- it is on the event type index: the column is compared by bytes everywhere the
-- provider compares it.
ALTER TABLE nitinol_journal
    ADD COLUMN content_type TEXT    NOT NULL,
    ADD COLUMN revision     INTEGER NOT NULL CHECK (revision >= 1);

CREATE INDEX nitinol_journal_event_type_revision
    ON nitinol_journal ((event_type COLLATE "C"), revision);

ALTER TABLE nitinol_snapshot
    ADD COLUMN snapshot_type TEXT    NOT NULL,
    ADD COLUMN content_type  TEXT    NOT NULL,
    ADD COLUMN revision      INTEGER NOT NULL CHECK (revision >= 1);
