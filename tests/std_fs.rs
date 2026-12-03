use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use chirp::{CapturedIo, Engine, EngineConfig};

#[test]
fn std_fs_basic_walk_and_temp_file() {
    let tmp_dir = std::env::temp_dir().join(format!("chirp_std_fs_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(tmp_dir.join("sub").join("nested")).expect("create nested");
    fs::create_dir_all(tmp_dir.join("fixtures")).expect("create fixtures");
    fs::create_dir_all(tmp_dir.join("dynamic_only")).expect("create dynamic_only");

    fs::write(tmp_dir.join("a.chirp"), "let x = 1;").expect("write a.chirp");
    fs::write(tmp_dir.join("sub").join("b.chirp"), "let y = 2;").expect("write b.chirp");
    fs::write(
        tmp_dir.join("sub").join("nested").join("c.chirp"),
        "let z = 3;",
    )
    .expect("write c.chirp");
    fs::write(tmp_dir.join("fixtures").join("skip.chirp"), "1 / 0;").expect("write skip.chirp");
    fs::write(tmp_dir.join("dynamic_only").join("dyn.chirp"), "1;").expect("write dyn.chirp");

    let src = format!(
        r#"
        let fs = _import("std/fs");
        let path = _import("std/path");
        let str = _import("std/string");
        let {{ nothing }} = _import("std/optional");

        let root = {root:?};
        _promise(fs.exists(root));
        _promise(fs.is_dir(root));
        _promise(!fs.is_file(root));

        let a_file = path.join(root, "a.chirp");
        _promise(fs.exists(a_file));
        _promise(fs.is_file(a_file));
        _promise(!fs.is_dir(a_file));
        _promise(fs.read_text(a_file) == "let x = 1;");

        let abs = fs.absolute(".");
        _promise(abs ∈ string);
        _promise(path.is_absolute(abs));

        // Write, read back, and remove a file.
        let created = path.join(root, "new_dir/hello.txt");
        _promise(fs.create_dir_all(path.parent(created)) == nothing);
        _promise(fs.write_text(created, "hello world") == nothing);
        _promise(fs.read_text(created) == "hello world");
        _promise(fs.remove_file(created) == nothing);
        _promise(!fs.exists(created));

        // Missing file returns `FsError`.
        let miss = fs.read_text(created);
        _promise(miss ∈ fs.FsError);
        _promise(str.len(miss.error) > 0);

        // `list_dir` returns sorted basenames.
        let entries = fs.list_dir(path.join(root, "sub"));
        _promise(entries == ["b.chirp", "nested"]);

        // `walk_files` with prune set.
        let walked = fs.walk_files(root, prune={{"fixtures"}});
        _promise(walked == [
            "a.chirp",
            "dynamic_only/dyn.chirp",
            "sub/b.chirp",
            "sub/nested/c.chirp",
        ]);

        let walked_static = fs.walk_files(root, prune={{"fixtures", "dynamic_only"}});
        _promise(walked_static == [
            "a.chirp",
            "sub/b.chirp",
            "sub/nested/c.chirp",
        ]);

        // `with_temp_file` creates, exposes, and cleans up the file.
        let res = fs.with_temp_file(suffix=".jsonl", body=fn(pos p: string) {{
            _promise(fs.exists(p));
            _promise(str.ends_with(p, ".jsonl"));
            _promise(fs.write_text(p, "line1\n") == nothing);
            {{ path = p, text = fs.read_text(p) }}
        }});
        _promise(res.text == "line1\n");
        _promise(!fs.exists(res.path));
        "#,
        root = tmp_dir.display().to_string(),
    );

    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(EngineConfig::default(), io).expect("init engine");
    engine
        .eval_source("<std_fs_test>", &src)
        .expect("std_fs script should succeed");

    let _ = fs::remove_dir_all(&tmp_dir);
}
