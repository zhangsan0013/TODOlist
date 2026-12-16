use super::*;
use std::fs::File;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

struct Sample(PathBuf);

impl Sample {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("todolist-store-{}", unique_id().unwrap()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn write(&self, name: &str, data: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        path
    }

    fn load(&self) -> TodoStore {
        TodoStore::load(self.0.clone()).unwrap()
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn ids(images: &[&ImageRef]) -> Vec<String> {
    images.iter().map(|image| image.id().to_owned()).collect()
}

#[test]
fn round_trip_preserves_unicode_and_order() {
    let todos = vec![
        Todo {
            id: 3,
            text: "给妈妈打电话\t时间待定".into(),
            done: false,
            important: true,
            created_at: Some(1_800_000_000),
            due: Some(Due::decode("2026-12-31 01:02Z").unwrap()),
            images: vec!["a".repeat(32), "1".repeat(32)],
        },
        Todo {
            id: 2,
            text: "Buy milk".into(),
            done: true,
            important: false,
            created_at: None,
            due: Some(Due::decode("2027-01-01").unwrap()),
            images: vec![],
        },
    ];
    assert_eq!(decode(&encode(&todos)).unwrap(), todos);
}

#[test]
fn malformed_files_are_rejected() {
    assert!(decode("wrong header\n").is_err());
    assert!(decode("MINIMAL_TODO_V1\n2\t1\tbad status\n").is_err());
    assert!(decode("MINIMAL_TODO_V1\n0\t1\tfirst\n0\t1\tduplicate\n").is_err());
    for line in [
        "0\t1\t4\t1\t\t",
        "0\t1\t4\tbad\t\t\t待办",
        "0\t1\t4\t\t2026-02-29\t\t待办",
        "0\t1\t4\t\t\t..\\todos.txt\t待办",
        "0\t1\t4\t\t\t0123456789abcdef0123456789abcdef,\t待办",
    ] {
        let error = decode(&format!("TODOLIST_V2\n{line}\n")).unwrap_err();
        assert!(error.contains("第 2 行"), "{error}");
    }
}

#[test]
fn old_list_is_imported_and_the_new_file_takes_precedence() {
    let sample = Sample::new();
    let original = "MINIMAL_TODO_V1\n1\t7\t旧事项\n";
    let old = sample.write("MinimalTodo/todos.txt", original);
    let mut store = sample.load();
    assert!(!store.todos()[0].important);
    store.edit(7, "新内容".into(), None, vec![]).unwrap();
    store.toggle_important(7).unwrap();
    store.remove(7).unwrap();
    assert_eq!(store.undo_remove().unwrap(), Some(7));
    let id = store.add("整理笔记".into(), true, None, vec![]).unwrap();
    store.toggle(id).unwrap();
    assert_eq!(id, 8);
    let reloaded = sample.load();
    assert_eq!(reloaded.todos(), store.todos());
    assert!(reloaded
        .todos()
        .iter()
        .all(|todo| todo.done && todo.important));
    assert_eq!(reloaded.todos()[1].text, "新内容");
    assert_eq!(reloaded.todos()[1].created_at, None);
    assert_eq!(fs::read_to_string(old).unwrap(), original);
    fs::write(&store.path, "TODOLIST_V1\n0\t?\t4\ttest\n").unwrap();
    assert!(TodoStore::load(sample.0.clone())
        .err()
        .unwrap()
        .contains("第 2 行"));
}

#[test]
fn first_save_failure_preserves_both_v1_formats_and_retry_migrates_losslessly() {
    for (path, original, important) in [
        (
            "MinimalTodo/todos.txt",
            "MINIMAL_TODO_V1\r\n1\t7\t  汉字\tB  \r\n0\t3\tA\r\n",
            false,
        ),
        (
            "TODOList/todos.txt",
            "TODOLIST_V1\r\n1\t1\t7\t  汉字\tB  \r\n0\t0\t3\tA\r\n",
            true,
        ),
    ] {
        let sample = Sample::new();
        let source = sample.write(path, original);
        let mut store = sample.load();
        let before = store.todos().to_vec();
        assert_eq!(before[0].text, "  汉字\tB  ");
        assert!(before[0].done && !before[1].done);
        assert_eq!(before[0].important, important);
        assert_eq!(before[1].id, 3);
        assert!(before
            .iter()
            .all(|t| t.created_at.is_none() && t.due.is_none() && t.images.is_empty()));
        let block = sample.write("TODOList/todos.tmp", "保留已有文件");
        let guard = deny_delete(&block);
        assert!(store.add("失败".into(), false, None, vec![]).is_err());
        assert_eq!(store.todos(), before);
        assert_eq!(sample.load().todos(), before);
        assert_eq!(fs::read_to_string(&source).unwrap(), original);
        assert_eq!(fs::read_to_string(&block).unwrap(), "保留已有文件");
        drop(guard);
        let id = store.add("成功".into(), true, None, vec![]).unwrap();
        assert_eq!(id, 8);
        assert_eq!(fs::read_to_string(&block).unwrap(), "保留已有文件");
        assert_eq!(&sample.load().todos()[1..], before);
        assert!(fs::read_to_string(&store.path)
            .unwrap()
            .starts_with("TODOLIST_V2\n"));
        if source != store.path {
            assert_eq!(fs::read_to_string(source).unwrap(), original);
        }
    }
}

#[test]
fn creation_is_set_on_add_then_kept_across_edits_status_undo_and_restart() {
    let sample = Sample::new();
    let mut store = sample.load();
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    };
    let start = now();
    let id = store.add("待办".into(), false, None, vec![]).unwrap();
    let created = store.todos()[0].created_at.unwrap();
    assert!((start..=now()).contains(&created));
    assert_eq!(sample.load().todos()[0].created_at, Some(created));
    // 固定一个过去的时间，以便识别同一秒内错误重写创建时间的行为。
    sample.write(
        "TODOList/todos.txt",
        "TODOLIST_V2\n0\t0\t1\t1234567890\t\t\t待办\n",
    );
    let mut store = sample.load();
    let due = Some(Due::decode("2026-12-31 01:02Z").unwrap());
    store.edit(id, "改过".into(), due, vec![]).unwrap();
    store.toggle(id).unwrap();
    store.toggle_important(id).unwrap();
    store.remove(id).unwrap();
    assert_eq!(store.undo_remove().unwrap(), Some(id));
    assert_eq!(sample.load().todos(), store.todos());
    assert_eq!(store.todos()[0].created_at, Some(1_234_567_890));
    assert_eq!(store.todos()[0].due, due);
}

#[test]
fn failed_changes_leave_the_list_intact() {
    let sample = Sample::new();
    let mut store = sample.load();
    let id = store.add("保留原文".into(), false, None, vec![]).unwrap();
    let before = store.todos().to_vec();
    fs::create_dir(store.path.with_extension("tmp")).unwrap();
    assert!(store.edit(id, "新内容".into(), None, vec![]).is_err());
    assert!(store.toggle_important(id).is_err());
    assert!(store.toggle(id).is_err());
    assert_eq!(store.todos(), before);
    assert_eq!(sample.load().todos(), before);
}

#[test]
fn input_is_trimmed_and_collapsed_to_one_line() {
    assert_eq!(
        normalize_input("  买牛奶\r\n\t 和面包  "),
        Some("买牛奶 和面包".to_owned())
    );
    assert_eq!(normalize_input(" \r\n\t "), None);
}

#[test]
fn same_names_keep_distinct_copies_and_undo_restores_a_viewable_image() {
    let sample = Sample::new();
    let mut store = sample.load();
    let files = store.image_files();
    let png = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/image/alpha.png"
    ));
    let a = sample.write("a/picture.png", png);
    let b = sample.write("b/picture.png", b"other image");
    let first = files.import(&a).unwrap();
    let second = files.import(&b).unwrap();
    assert_ne!(first.id(), second.id());
    assert_ne!(first.path(), second.path());
    let ids = ids(&[&first, &second]);
    let pending = first.path().to_path_buf();
    assert!(crate::image::decode(&pending, 10, 10).is_ok());
    let id = store.add("图片".into(), false, None, ids.clone()).unwrap();
    assert!(!pending.exists());
    assert_eq!(fs::read(first.path()).unwrap(), png);
    assert_eq!(fs::read(second.path()).unwrap(), b"other image");
    assert_eq!(fs::read(&a).unwrap(), png);
    assert_eq!(fs::read(b).unwrap(), b"other image");
    drop((first, second, store));
    fs::remove_file(a).unwrap();

    let mut store = sample.load();
    let files = store.image_files();
    assert_eq!(store.todos()[0].images, ids);
    store.remove(id).unwrap();
    assert!(store.can_undo());
    assert_eq!(files.clear_cache().unwrap(), Cleanup::default());
    assert_eq!(store.undo_remove().unwrap(), Some(id));
    let restored = files.hold(&store.todos()[0].images[0]).unwrap();
    let bitmap = crate::image::decode(restored.path(), 10, 10).unwrap();
    assert_eq!(bitmap.pixels, [0xff0000, 0x7fff7f, 0xffffff, 0]);
    assert_eq!(sample.load().todos()[0].images, ids);
}

#[test]
fn closing_a_draft_releases_only_its_own_uncommitted_copies() {
    let sample = Sample::new();
    let store = sample.load();
    let files = store.image_files();
    let source = sample.write("original.png", b"preserve");
    let draft = files.import(&source).unwrap();
    let second = files.import(&source).unwrap();
    let path = draft.path().to_path_buf();
    let preview = draft.clone();
    let reader = files.hold(draft.id()).unwrap();
    drop(draft);
    drop(preview);
    assert_eq!(files.cache_size().unwrap(), Cleanup::default());
    // 不共享进程内引用表的扫描器也不能清理正在使用的草稿。
    assert_eq!(
        sample.load().image_files().clear_cache().unwrap(),
        Cleanup::default()
    );
    assert_eq!(fs::read(reader.path()).unwrap(), b"preserve");
    drop(reader);
    assert!(!path.exists());
    assert_eq!(fs::read(second.path()).unwrap(), b"preserve");
    assert_eq!(fs::read(source).unwrap(), b"preserve");
    assert!(!store.path.exists());
}

#[test]
fn deleting_shared_copies_waits_for_undo_drafts_and_preview() {
    let sample = Sample::new();
    let mut store = sample.load();
    let files = store.image_files();
    let original = sample.write("original.png", b"source");
    let draft = files.import(&original).unwrap();
    let one = store.add("A".into(), false, None, ids(&[&draft])).unwrap();
    let two = store.add("B".into(), false, None, ids(&[&draft])).unwrap();
    let path = draft.path().to_path_buf();
    let preview = files.hold(draft.id()).unwrap();
    store.edit(one, "编辑".into(), None, vec![]).unwrap();
    assert!(path.exists());
    store.remove(two).unwrap();
    store.add("结束撤销".into(), false, None, vec![]).unwrap();
    assert!(!store.can_undo());
    drop(draft);
    assert_eq!(fs::read(preview.path()).unwrap(), b"source");
    drop(preview);
    assert!(!path.exists());
    assert_eq!(fs::read(original).unwrap(), b"source");
}

#[test]
fn restarting_and_reusing_highest_todo_id_cannot_reuse_an_attachment() {
    let sample = Sample::new();
    let mut store = sample.load();
    let old = store
        .image_files()
        .import(&sample.write("old.png", b"old"))
        .unwrap();
    let id = store.add("old".into(), false, None, ids(&[&old])).unwrap();
    let old_path = old.path().to_owned();
    store.remove(id).unwrap();
    drop(old);
    assert!(old_path.exists());
    drop(store);
    assert!(!old_path.exists());
    // 模拟未知来源的旧副本，重启后不根据待办编号认领或回收它。
    fs::write(&old_path, b"unknown").unwrap();
    let mut restarted = sample.load();
    let files = restarted.image_files();
    let new = files.import(&sample.write("new.png", b"new")).unwrap();
    assert_eq!(
        restarted
            .add("new".into(), false, None, ids(&[&new]))
            .unwrap(),
        id
    );
    assert_ne!(new.path(), old_path);
    assert_eq!(files.clear_cache().unwrap(), Cleanup::default());
    assert_eq!(fs::read(new.path()).unwrap(), b"new");
    assert_eq!(fs::read(old_path).unwrap(), b"unknown");
}

#[test]
fn missing_copies_do_not_block_editing_or_removing_a_reference() {
    let sample = Sample::new();
    let image = "f".repeat(32);
    sample.write(
        "TODOList/todos.txt",
        format!("TODOLIST_V2\n0\t0\t1\t\t\t{image}\t待办\n"),
    );
    let mut store = sample.load();
    let detached = store.image_files().hold(&image).unwrap();
    assert!(!detached.path().exists());
    store
        .edit(1, "新内容".into(), None, ids(&[&detached]))
        .unwrap();
    assert_eq!(store.todos()[0].images, [image]);
    store.edit(1, "新内容".into(), None, vec![]).unwrap();
    assert!(sample.load().todos()[0].images.is_empty());
    assert!(store
        .edit(1, "非法引用".into(), None, vec!["../other".into()])
        .is_err());
    assert_eq!(store.todos()[0].text, "新内容");
}

#[test]
fn actual_copy_read_error_leaves_no_partial_file_or_list_change() {
    #[link(name = "kernel32")]
    extern "system" {
        fn LockFile(
            file: *mut std::ffi::c_void,
            low: u32,
            high: u32,
            len_low: u32,
            len_high: u32,
        ) -> i32;
    }
    let sample = Sample::new();
    let mut store = sample.load();
    store.add("原待办".into(), false, None, vec![]).unwrap();
    let before = fs::read(&store.path).unwrap();
    let source = sample.write("locked.png", vec![0x55; 128 * 1024]);
    let lock = File::open(&source).unwrap();
    // 允许打开和读取前半段，在 Windows 文件锁处触发实际的读取失败。
    assert_ne!(
        unsafe { LockFile(lock.as_raw_handle(), 64 * 1024, 0, 1, 0) },
        0
    );
    assert!(store.image_files().import(&source).is_err());
    drop(lock);
    assert_eq!(fs::read(&source).unwrap(), vec![0x55; 128 * 1024]);
    assert_eq!(fs::read(&store.path).unwrap(), before);
    assert_eq!(
        fs::read_dir(sample.0.join("TODOList/images"))
            .unwrap()
            .count(),
        0
    );
}

fn deny_delete(path: &Path) -> File {
    OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
        .unwrap()
}

#[test]
fn failed_image_promotion_and_list_replacement_preserve_the_old_list_and_draft() {
    let sample = Sample::new();
    let mut store = sample.load();
    let files = store.image_files();
    let old = files.import(&sample.write("old", b"old")).unwrap();
    let id = store.add("old".into(), false, None, ids(&[&old])).unwrap();
    let old_path = old.path().to_owned();
    drop(old);
    let deleted = store.add("undo".into(), false, None, vec![]).unwrap();
    store.remove(deleted).unwrap();
    let before = store.todos().to_vec();
    let saved = fs::read(&store.path).unwrap();
    let first = files.import(&sample.write("a", b"a")).unwrap();
    let second = files.import(&sample.write("b", b"b")).unwrap();
    let temporary = first.path().to_owned();
    let locked = deny_delete(second.path());
    assert!(store
        .edit(id, "new".into(), None, ids(&[&first, &second]))
        .is_err());
    assert_eq!(first.path(), temporary);
    assert_eq!(fs::read(first.path()).unwrap(), b"a");
    drop(locked);

    let lock = deny_delete(&store.path);
    assert!(store
        .edit(id, "new".into(), None, ids(&[&first, &second]))
        .is_err());
    assert!(store
        .add("new".into(), false, None, ids(&[&first]))
        .is_err());
    assert!(store.remove(id).is_err());
    assert!(store.undo_remove().is_err());
    assert!(store.can_undo());
    assert_eq!(store.todos(), before);
    assert_eq!(fs::read(&store.path).unwrap(), saved);
    assert_eq!(fs::read(&old_path).unwrap(), b"old");
    assert_eq!(first.path(), temporary);
    assert_eq!(fs::read(second.path()).unwrap(), b"b");
    assert!(!store.path.with_extension("tmp").exists());
    drop(lock);
    assert_eq!(store.undo_remove().unwrap(), Some(deleted));
    store
        .edit(id, "new".into(), None, ids(&[&first, &second]))
        .unwrap();
    assert!(!old_path.exists());
    assert_eq!(sample.load().todos(), store.todos());
    assert_eq!(fs::read(first.path()).unwrap(), b"a");
}

#[test]
fn cache_only_counts_and_removes_known_idle_imports_and_reports_partial_failures() {
    let sample = Sample::new();
    let files = sample.load().image_files();
    assert_eq!(files.cache_size().unwrap(), Cleanup::default());
    let name = |hex: &str| format!("TODOList/images/todo-import-{}.part", hex.repeat(32));
    let idle = sample.write(&name("1"), b"123");
    let locked = sample.write(&name("2"), b"busy");
    let guard = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&locked)
        .unwrap();
    let read_only = sample.write(&name("3"), b"4567");
    let original = read_only.metadata().unwrap().permissions();
    let mut permissions = original.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&read_only, permissions).unwrap();
    let unknown = sample.write("TODOList/images/todo-import-unrecognized.part", b"keep");
    let outside = sample.write("TODOList/other.part", b"keep");
    let folder = sample.0.join(name("4"));
    fs::create_dir(&folder).unwrap();
    assert_eq!(
        files.cache_size().unwrap(),
        Cleanup {
            files: 2,
            bytes: 7,
            failed: 0
        }
    );
    let actual = files.clear_cache().unwrap();
    fs::set_permissions(&read_only, original).unwrap();
    assert_eq!(
        actual,
        Cleanup {
            files: 1,
            bytes: 3,
            failed: 1
        }
    );
    assert!(!idle.exists());
    assert!(
        locked.exists()
            && read_only.exists()
            && unknown.exists()
            && outside.exists()
            && folder.exists()
    );
    drop(guard);
    assert_eq!(
        files.clear_cache().unwrap(),
        Cleanup {
            files: 2,
            bytes: 8,
            failed: 0
        }
    );
    assert_eq!(files.cache_size().unwrap(), Cleanup::default());
}
