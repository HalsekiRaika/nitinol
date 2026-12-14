//! The order `read_shapes` hands the declarations back in, which is the order
//! `niti shape dump` prints them on stdout.

use std::fs;
use std::path::{Path, PathBuf};

use niti_internal::{read_shapes, write_crate_shapes, Declaration, Info, Kind, ShapeNode};

fn declaration(kind: Kind, path: &str) -> Declaration {
    Declaration::new(
        kind,
        path.to_owned(),
        1,
        "text/plain".to_owned(),
        ShapeNode::Prim {
            name: "u8".to_owned(),
        },
        Info {
            type_path: "x::Y".to_owned(),
            codec: "x::C".to_owned(),
            crate_name: "x".to_owned(),
            serialize: "absent".to_owned(),
            deserialize: "absent".to_owned(),
        },
    )
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("read-shapes-{name}"));
    if dir.exists() {
        fs::remove_dir_all(&dir).expect("remove a previous scratch directory");
    }
    fs::create_dir_all(&dir).expect("create a scratch directory");
    dir
}

/// The order stays that of the former file names, `<kind>.<path>.json`,
/// whichever crate declares each: a path that another extends with `.b`
/// comes after it, as `a.b.json` sorts before `a.json`, and every event
/// comes before every snapshot.
#[test]
fn declarations_are_read_back_in_the_order_of_kind_and_path_file_name() {
    let dir = scratch("order");
    write_crate_shapes(&dir, "b", &[declaration(Kind::Event, "a")]).expect("write b");
    write_crate_shapes(
        &dir,
        "a",
        &[
            declaration(Kind::Snapshot, "a"),
            declaration(Kind::Event, "a.b"),
        ],
    )
    .expect("write a");

    let read = read_shapes(&dir).expect("read");

    assert_eq!(
        read,
        vec![
            declaration(Kind::Event, "a.b"),
            declaration(Kind::Event, "a"),
            declaration(Kind::Snapshot, "a"),
        ]
    );
    fs::remove_dir_all(&dir).expect("remove the scratch directory");
}
