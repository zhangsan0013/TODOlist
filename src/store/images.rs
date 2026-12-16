use super::{unique_id, Todo};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;

const IMPORT_PREFIX: &str = "todo-import-";
const IMPORT_SUFFIX: &str = ".part";
const REPARSE_POINT: u32 = 0x400;

#[derive(Clone)]
pub struct ImageFiles(Arc<Files>);

struct Files {
    directory: PathBuf,
    references: Mutex<HashMap<String, Usage>>,
}

#[derive(Default)]
struct Usage {
    // 同一张图可同时被清单、撤销项、多个草稿和预览引用。
    count: usize,
    draft: Option<Arc<Draft>>,
}

struct Draft {
    path: PathBuf,
    moved: AtomicBool,
    // 进程退出时系统释放句柄，之后清理才可独占打开未提交的副本。
    _guard: File,
}

#[derive(Clone)]
pub struct ImageRef(Arc<Image>);

struct Image {
    id: String,
    path: PathBuf,
    draft: Option<Arc<Draft>>,
    files: ImageFiles,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cleanup {
    pub files: usize,
    pub bytes: u64,
    pub failed: usize,
}

impl ImageRef {
    pub fn id(&self) -> &str {
        &self.0.id
    }

    pub fn path(&self) -> &Path {
        if let Some(draft) = &self.0.draft {
            if !draft.moved.load(Ordering::Acquire) {
                return &draft.path;
            }
        }
        &self.0.path
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        self.files.release(std::slice::from_ref(&self.id));
    }
}

impl ImageFiles {
    pub(super) fn new(directory: PathBuf, todos: &[Todo]) -> Self {
        let mut references = HashMap::<String, Usage>::new();
        for id in todos.iter().flat_map(|todo| &todo.images) {
            references.entry(id.clone()).or_default().count += 1;
        }
        Self(Arc::new(Files {
            directory: directory.join("images"),
            references: Mutex::new(references),
        }))
    }

    pub fn import(&self, source: &Path) -> Result<ImageRef, String> {
        self.copy_image(source)
            .map_err(|error| format!("无法导入图片 {}：{error}", source.display()))
    }

    pub fn hold(&self, id: &str) -> Result<ImageRef, String> {
        let mut references = self.0.references.lock().unwrap();
        let usage = references
            .get_mut(id)
            .ok_or_else(|| format!("找不到图片引用 {id}"))?;
        usage.count += 1;
        Ok(self.handle(id.to_owned(), usage.draft.clone()))
    }

    pub fn cache_size(&self) -> Result<Cleanup, String> {
        self.scan(false)
    }

    pub fn clear_cache(&self) -> Result<Cleanup, String> {
        self.scan(true)
    }

    fn path(&self, id: &str) -> PathBuf {
        self.0.directory.join(format!("{id}.img"))
    }

    fn handle(&self, id: String, draft: Option<Arc<Draft>>) -> ImageRef {
        ImageRef(Arc::new(Image {
            path: self.path(&id),
            id,
            draft,
            files: self.clone(),
        }))
    }

    fn copy_image(&self, source: &Path) -> io::Result<ImageRef> {
        let mut input = File::open(source)?;
        let directory = &self.0.directory;
        let parent = directory.parent().unwrap();
        fs::create_dir_all(parent)?;
        check_directory(parent)?;
        fs::create_dir_all(directory)?;
        check_directory(directory)?;

        let id = unique_id()?;
        let path = directory.join(format!("{IMPORT_PREFIX}{id}{IMPORT_SUFFIX}"));
        let mut output = OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(&path)?;
        let copied = io::copy(&mut input, &mut output).and_then(|_| output.sync_all());
        // 复制期间独占文件，切换为可预览的只读句柄时和清理互斥。
        let mut references = self.0.references.lock().unwrap();
        drop(output);
        let result = copied.and_then(|_| {
            if references.contains_key(&id) || self.path(&id).try_exists()? {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "图片编号已存在",
                ));
            }
            File::open(&path)
        });
        let guard = match result {
            Ok(file) => file,
            Err(error) => {
                remove_owned(&path);
                return Err(error);
            }
        };
        let draft = Arc::new(Draft {
            path,
            moved: AtomicBool::new(false),
            _guard: guard,
        });
        references.insert(
            id.clone(),
            Usage {
                count: 1,
                draft: Some(draft.clone()),
            },
        );
        Ok(self.handle(id, Some(draft)))
    }

    // 清单已写入临时文件并刷盘。先就地改名，全部成功后才替换清单。
    pub(super) fn commit(
        &self,
        ids: &[String],
        replace: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        if ids.is_empty() {
            return replace();
        }
        let mut references = self.0.references.lock().unwrap();
        let mut moved = Vec::new();
        let result = (|| {
            for id in ids {
                let usage = references.get(id).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, format!("找不到图片引用 {id}"))
                })?;
                let Some(draft) = &usage.draft else { continue };
                let target = self.path(id);
                if draft.moved.load(Ordering::Acquire) {
                    check_image(&target)?;
                } else {
                    move_image(&draft.path, &target)?;
                    draft.moved.store(true, Ordering::Release);
                    moved.push((draft, target));
                }
            }
            replace()
        })();
        if let Err(mut error) = result {
            for (draft, target) in moved {
                match move_image(&target, &draft.path) {
                    Ok(()) => draft.moved.store(false, Ordering::Release),
                    Err(rollback) => {
                        error = io::Error::new(
                            error.kind(),
                            format!("{error}，无法移回草稿：{rollback}"),
                        );
                    }
                }
            }
            return Err(error);
        }
        for id in ids {
            let usage = references.get_mut(id).unwrap();
            usage.count += 1;
            usage.draft = None;
        }
        Ok(())
    }

    pub(super) fn release(&self, ids: &[String]) {
        let mut references = self.0.references.lock().unwrap();
        for id in ids {
            let usage = references.get_mut(id).unwrap();
            usage.count -= 1;
            if usage.count == 0 {
                let usage = references.remove(id).unwrap();
                match usage.draft {
                    Some(draft) if !draft.moved.load(Ordering::Acquire) => {
                        remove_owned(&draft.path)
                    }
                    _ => remove_owned(&self.path(id)),
                }
            }
        }
    }

    fn scan(&self, remove: bool) -> Result<Cleanup, String> {
        let directory = &self.0.directory;
        let entries = match check_directories(directory).and_then(|_| fs::read_dir(directory)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Cleanup::default()),
            Err(error) => return Err(format!("无法检查图片目录 {}：{error}", directory.display())),
        };
        let mut result = Cleanup::default();
        for entry in entries {
            let Ok(entry) = entry else {
                result.failed += 1;
                continue;
            };
            let name = entry.file_name();
            let Some(id) = name
                .to_str()
                .and_then(|name| name.strip_prefix(IMPORT_PREFIX))
                .and_then(|name| name.strip_suffix(IMPORT_SUFFIX))
                .filter(|id| valid_id(id))
            else {
                continue;
            };
            let references = self.0.references.lock().unwrap();
            if references.contains_key(id) {
                continue;
            }
            match inspect_temporary(&entry.path(), remove) {
                Ok(Some(bytes)) => {
                    result.files += 1;
                    result.bytes += bytes;
                }
                Ok(None) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => {}
                Err(_) => result.failed += 1,
            }
        }
        Ok(result)
    }
}

fn check_directory(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || metadata.file_attributes() & REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "图片目录无效或为重解析点",
        ));
    }
    Ok(())
}

fn check_directories(directory: &Path) -> io::Result<()> {
    check_directory(directory.parent().unwrap())?;
    check_directory(directory)
}

fn check_image(path: &Path) -> io::Result<()> {
    check_directories(path.parent().unwrap())?;
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "图片副本不是普通文件",
        ));
    }
    Ok(())
}

fn move_image(from: &Path, to: &Path) -> io::Result<()> {
    check_image(from)?;
    match fs::symlink_metadata(to) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("图片目标已存在：{}", to.display()),
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::rename(from, to),
        Err(error) => Err(error),
    }
}

fn remove_owned(path: &Path) {
    let result = check_image(path).and_then(|_| fs::remove_file(path));
    if let Err(error) = result {
        if error.kind() != io::ErrorKind::NotFound {
            eprintln!("无法删除图片副本 {}：{error}", path.display());
        }
    }
}

fn inspect_temporary(path: &Path, remove: bool) -> io::Result<Option<u64>> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT != 0 {
        return Ok(None);
    }
    let file = OpenOptions::new().read(true).share_mode(0).open(path)?;
    let bytes = file.metadata()?.len();
    if remove {
        drop(file);
        check_directories(path.parent().unwrap())?;
        fs::remove_file(path)?;
    }
    Ok(Some(bytes))
}

pub(super) fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
