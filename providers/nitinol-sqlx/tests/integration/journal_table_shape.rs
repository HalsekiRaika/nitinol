//! What the provider's migrations leave behind for a row to state its format
//! and its revision in.
//!
//! ```gherkin
//! Feature: nitinol-sqlx journal envelope columns (Postgres)
//!
//!   Scenario: every row states its content type and revision
//!     Given a migrated schema
//!     When its tables are read
//!     Then nitinol_journal holds a content_type of type text and a revision
//!          of type integer, neither nullable and neither with a default
//!
//!   Scenario: a revision is at least 1
//!     Given a migrated schema
//!     When a row with revision 0 is inserted
//!     Then the database refuses it with a check violation
//!     And the same row at revision 1 is taken
//!
//!   Scenario: rows can be found by type and revision
//!     Given a migrated schema
//!     Then nitinol_journal has an index named
//!          nitinol_journal_event_type_revision over event_type, compared
//!          byte by byte, and revision
//! ```
//!
//! The store's own API writes every row with both values, so it cannot show
//! that the columns refuse a row without them. A default would be the quiet
//! way to lose that: a row written past the store, or one left over from
//! before the migration, would state a format nobody chose. The columns having
//! no default is also what makes the migration fail on a journal that already
//! holds rows, rather than fill them with a guess.
//!
//! Running any of this needs a database. Where none can be reached the clause
//! judges nothing, which is not evidence that it holds.

use super::harness;

use sqlx::PgPool;

/// The SQLSTATE Postgres reports a row breaking a `CHECK` constraint with.
const CHECK_VIOLATION: &str = "23514";

/// `(type, whether it may be null, its default)` of each of `columns` in
/// `table_name`, in name order — what the schema `pool` is pointed at holds.
async fn shape_of(
    pool: &PgPool,
    table_name: &str,
    columns: &[&str],
) -> Vec<(String, String, String, Option<String>)> {
    let columns: Vec<String> = columns.iter().map(|column| (*column).to_owned()).collect();
    sqlx::query_as(
        r#"
        SELECT column_name::text, data_type::text, is_nullable::text, column_default::text
          FROM information_schema.columns
         WHERE table_schema = current_schema()
           AND table_name = $1
           AND column_name = ANY($2)
         ORDER BY column_name
        "#,
    )
    .bind(table_name)
    .bind(columns)
    .fetch_all(pool)
    .await
    .expect("reading the catalog of a database this run reached must answer")
}

/// The columns `index_name` is over, in key order, each with the collation it
/// compares by — `None` for a column of a type that has none.
async fn index_columns(pool: &PgPool, index_name: &str) -> Vec<(String, Option<String>)> {
    sqlx::query_as(
        r#"
        SELECT attribute.attname::text, collated.collname::text
          FROM pg_index AS described
          JOIN pg_class AS index_class ON index_class.oid = described.indexrelid
          JOIN pg_namespace AS namespace ON namespace.oid = index_class.relnamespace
         CROSS JOIN LATERAL unnest(described.indkey::int2[], described.indcollation::oid[])
               WITH ORDINALITY AS keyed(attnum, collation_oid, position)
          JOIN pg_attribute AS attribute
            ON attribute.attrelid = described.indrelid
           AND attribute.attnum = keyed.attnum
          LEFT JOIN pg_collation AS collated ON collated.oid = keyed.collation_oid
         WHERE namespace.nspname = current_schema()
           AND index_class.relname = $1
         ORDER BY keyed.position
        "#,
    )
    .bind(index_name)
    .fetch_all(pool)
    .await
    .expect("reading the catalog of a database this run reached must answer")
}

/// Inserts one journal row past the store at `revision`, answering the SQLSTATE
/// the database refused it with, or `None` where it was taken.
async fn insert_at_revision(pool: &PgPool, sequence: i64, revision: i32) -> Option<String> {
    let outcome = sqlx::query(
        r#"
        INSERT INTO nitinol_journal
            (persistence_id, sequence_number, global_sequence, event_type, payload, occurred_at,
             content_type, revision)
        VALUES ('sqlx.journal-shape', $1, $1, 'sqlx.journal-shape.Row', '\x00'::bytea,
                '2023-11-14 22:13:20+00'::timestamptz, 'application/octet-stream', $2)
        "#,
    )
    .bind(sequence)
    .bind(revision)
    .execute(pool)
    .await;
    match outcome {
        Ok(_) => None,
        Err(refusal) => Some(
            refusal
                .as_database_error()
                .and_then(|database| database.code())
                .map(|code| code.into_owned())
                .unwrap_or_else(|| panic!("the insert failed short of the database: {refusal}")),
        ),
    }
}

fn required_without_default(
    name: &str,
    data_type: &str,
) -> (String, String, String, Option<String>) {
    (name.to_owned(), data_type.to_owned(), "NO".to_owned(), None)
}

#[tokio::test]
async fn every_journal_row_states_its_content_type_and_revision_with_no_default() {
    let Some(backend) = harness::postgres_backend().await else {
        return;
    };
    let schema = backend.migrated_schema().await;
    let pool = schema.pool();

    assert_eq!(
        shape_of(&pool, "nitinol_journal", &["content_type", "revision"]).await,
        vec![
            required_without_default("content_type", "text"),
            required_without_default("revision", "integer"),
        ],
        "the migrations must leave every journal row stating the content type and the revision \
         it was written in, both required and neither defaulted: a row is never left stating a \
         format nobody chose"
    );
}

#[tokio::test]
async fn a_journal_row_at_revision_zero_is_refused() {
    let Some(backend) = harness::postgres_backend().await else {
        return;
    };
    let schema = backend.migrated_schema().await;
    let pool = schema.pool();

    assert_eq!(
        insert_at_revision(&pool, 1, 1).await,
        None,
        "a row at revision 1 is taken, or the refusal below says nothing about the revision"
    );
    assert_eq!(
        insert_at_revision(&pool, 2, 0).await.as_deref(),
        Some(CHECK_VIOLATION),
        "revisions are numbered from 1, so the journal refuses a row at revision 0 with a check \
         violation"
    );
}

#[tokio::test]
async fn the_journal_is_indexed_by_event_type_and_revision() {
    let Some(backend) = harness::postgres_backend().await else {
        return;
    };
    let schema = backend.migrated_schema().await;
    let pool = schema.pool();
    assert_eq!(
        index_columns(&pool, "nitinol_journal_event_type_global_sequence").await,
        vec![
            ("event_type".to_owned(), Some("C".to_owned())),
            ("global_sequence".to_owned(), None),
        ],
        "the catalog reading below must see an index the migrations already leave, or an empty \
         answer from it says nothing"
    );

    assert_eq!(
        index_columns(&pool, "nitinol_journal_event_type_revision").await,
        vec![
            ("event_type".to_owned(), Some("C".to_owned())),
            ("revision".to_owned(), None),
        ],
        "the journal must be indexed by event type, compared byte by byte as every other read \
         of the column is, and then by revision, so the rows of one type at one revision are \
         found without reading the journal through"
    );
}
