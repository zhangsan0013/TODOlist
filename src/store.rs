mod images;

pub use images::{Cleanup, ImageFiles, ImageRef};

use crate::time::Due;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const FILE_HEADER: &str = "TODOLIST_V2";
const V1_HEADER: &str = "TODOLIST_V1";
const OLD_HEADER: &str = "MINIMAL_TODO_V1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Todo {
    pub id: u64,
    pub text: String,
    pub done: bool,
    pub important: bool,
    pub created_at: Option<u64>,
    pub due: Option<Due>,
    pub images: Vec<String>,
}

impl Todo {
    pub fn plain(&self) -> bool {
        self.created_at.is_none() && self.due.is_none() && self.images.is_empty()
    }
}

pub struct TodoStore {
    path: PathBuf,
    todos: Vec<Todo>,
    next_id: u64,
    last_deleted: Option<(Todo, usize)>,
    image_files: ImageFiles,
}

impl TodoStore {
    pub fn load(base: PathBuf) -> Result<Self, String> {
        let directory = base.join("TODOList");
        let path = directory.join("todos.txt");
        // 新版首次保存前可读取旧清单，始终只写入新版目录。
        let source = if path
            .try_exists()
            .map_err(|error| format!("无法检查数据文件 {}：{error}", path.display()))?
        {
            path.clone()
        } else {
            base.join("MinimalTodo").join("todos.txt")
        };
        let todos = match fs::read_to_string(&source) {
            Ok(contents) => decode(&contents)
                .map_err(|message| format!("数据文件 {} 无法读取：{message}", source.display()))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => {
                return Err(format!("数据文件 {} 无法读取：{error}", source.display()));
            }
        };
        let next_id = todos
            .iter()
            .map(|todo| todo.id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(|| format!("数据文件 {} 的编号已耗尽", source.display()))?;
        Ok(Self {
            path,
            image_files: ImageFiles::new(directory, &todos),
            todos,
            next_id,
            last_deleted: None,
        })
    }

    pub fn todos(&self) -> &[Todo] {
        &self.todos
    }

    pub fn image_files(&self) -> ImageFiles {
        self.image_files.clone()
    }

    pub fn completed_count(&self) -> usize {
        self.todos.iter().filter(|todo| todo.done).count()
    }

    pub fn can_undo(&self) -> bool {
        self.last_deleted.is_some()
    }

    pub fn add(
        &mut self,
        text: String,
        important: bool,
        due: Option<Due>,
        images: Vec<String>,
    ) -> Result<u64, String> {
        let id = self.next_id;
        let next_id = id.checked_add(1).ok_or("待办编号已耗尽")?;
        let created_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| format!("无法记录创建时间：{error}"))?
            .as_secs();
        self.todos.insert(
            0,
            Todo {
                id,
                text,
                done: false,
                important,
                created_at: Some(created_at),
                due,
                images,
            },
        );
        if let Err(error) = self.save(&self.todos[0].images) {
            self.todos.remove(0);
            return Err(error);
        }
        self.next_id = next_id;
        self.clear_undo();
        Ok(id)
    }

    pub fn toggle(&mut self, id: u64) -> Result<(), String> {
        self.update(id, |todo| todo.done = !todo.done)
    }

    pub fn toggle_important(&mut self, id: u64) -> Result<(), String> {
        self.update(id, |todo| todo.important = !todo.important)
    }

    pub fn edit(
        &mut self,
        id: u64,
        text: String,
        due: Option<Due>,
        images: Vec<String>,
    ) -> Result<(), String> {
        self.update(id, |todo| {
            todo.text = text;
            todo.due = due;
            todo.images = images;
        })
    }

    fn update(&mut self, id: u64, change: impl FnOnce(&mut Todo)) -> Result<(), String> {
        let index = self
            .todos
            .iter()
            .position(|todo| todo.id == id)
            .ok_or_else(|| format!("找不到待办 {id}"))?;
        let previous = self.todos[index].clone();
        change(&mut self.todos[index]);
        let changed_images = previous.images != self.todos[index].images;
        let images = if changed_images {
            self.todos[index].images.as_slice()
        } else {
            &[]
        };
        if let Err(error) = self.save(images) {
            self.todos[index] = previous;
            return Err(error);
        }
        if changed_images {
            self.image_files.release(&previous.images);
        }
        Ok(())
    }

    pub fn remove(&mut self, id: u64) -> Result<(), String> {
        let Some(index) = self.todos.iter().position(|todo| todo.id == id) else {
            return Ok(());
        };
        let removed = self.todos.remove(index);
        if let Err(error) = self.save(&[]) {
            self.todos.insert(index, removed);
            return Err(error);
        }
        self.clear_undo();
        self.last_deleted = Some((removed, index));
        Ok(())
    }

    fn clear_undo(&mut self) {
        if let Some((todo, _)) = self.last_deleted.take() {
            self.image_files.release(&todo.images);
        }
    }

    pub fn undo_remove(&mut self) -> Result<Option<u64>, String> {
        let Some((todo, index)) = self.last_deleted.clone() else {
            return Ok(None);
        };
        let id = todo.id;
        let insert_at = index.min(self.todos.len());
        self.todos.insert(insert_at, todo);
        if let Err(error) = self.save(&[]) {
            self.todos.remove(insert_at);
            return Err(error);
        }
        self.last_deleted = None;
        Ok(Some(id))
    }

    fn save(&self, images: &[String]) -> Result<(), String> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| "数据文件没有有效的父目录".to_owned())?;
        fs::create_dir_all(parent)
            .map_err(|error| format!("无法创建数据目录 {}：{error}", parent.display()))?;

        let mut temporary = self.path.with_extension("tmp");
        if temporary.is_file() {
            // 中断的保存可能留下临时文件。保留其内容，确认没有写入者后另选文件名。
            OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&temporary)
                .map_err(|error| {
                    format!("无法独占临时数据文件 {}：{error}", temporary.display())
                })?;
            let suffix = unique_id().map_err(|error| format!("无法分配临时文件名：{error}"))?;
            temporary = self.path.with_extension(format!("{suffix}.tmp"));
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| format!("无法创建临时数据文件 {}：{error}", temporary.display()))?;
        let write_result = (|| -> io::Result<()> {
            file.write_all(encode(&self.todos).as_bytes())?;
            file.sync_all()?;
            drop(file);
            self.image_files
                .commit(images, || replace_file(&temporary, &self.path))
        })();
        if let Err(error) = write_result {
            if let Err(cleanup) = fs::remove_file(&temporary) {
                return Err(format!(
                    "保存失败：{error}，无法移除临时数据文件 {}：{cleanup}",
                    temporary.display()
                ));
            }
            return Err(format!("无法保存数据文件 {}：{error}", self.path.display()));
        }
        Ok(())
    }
}

impl Drop for TodoStore {
    fn drop(&mut self) {
        self.clear_undo();
    }
}

// 连续保存时 Windows 可能暂时拒绝替换。仅重试改名，写入和附件提交不重放。
pub(crate) fn replace_file(temporary: &Path, destination: &Path) -> io::Result<()> {
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};
    for wait in [5, 15] {
        match fs::rename(temporary, destination) {
            Err(error)
                if matches!(
                    error.raw_os_error().map(|c| c as u32),
                    Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION)
                ) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(wait));
            }
            result => return result,
        }
    }
    fs::rename(temporary, destination)
}

pub fn data_directory() -> Result<PathBuf, String> {
    crate::paths::data_directory()
}

fn unique_id() -> io::Result<String> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos() as u64;
    Ok(format!(
        "{stamp:016x}{:08x}{:08x}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

pub fn normalize_input(input: &str) -> Option<String> {
    let mut output = String::new();
    let mut pending_space = false;
    for character in input.trim().chars() {
        if character.is_whitespace() {
            pending_space = !output.is_empty();
            continue;
        }
        if pending_space {
            output.push(' ');
            pending_space = false;
        }
        output.push(character);
    }
    (!output.is_empty()).then_some(output)
}

fn encode(todos: &[Todo]) -> String {
    let mut output = String::from(FILE_HEADER);
    output.push('\n');
    for todo in todos {
        output.push(if todo.done { '1' } else { '0' });
        output.push('\t');
        output.push(if todo.important { '1' } else { '0' });
        output.push('\t');
        output.push_str(&todo.id.to_string());
        output.push('\t');
        if let Some(created_at) = todo.created_at {
            output.push_str(&created_at.to_string());
        }
        output.push('\t');
        if let Some(due) = todo.due {
            output.push_str(&due.encode());
        }
        output.push('\t');
        output.push_str(&todo.images.join(","));
        output.push('\t');
        output.push_str(&todo.text);
        output.push('\n');
    }
    output
}

fn decode(contents: &str) -> Result<Vec<Todo>, String> {
    let mut lines = contents.lines();
    let field_count = match lines.next() {
        Some(FILE_HEADER) => 7,
        Some(V1_HEADER) => 4,
        Some(OLD_HEADER) => 3,
        _ => return Err("文件格式不受支持".to_owned()),
    };

    let mut todos = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    for (offset, line) in lines.enumerate() {
        let line_number = offset + 2;
        // 正文始终在最后一列，保留旧版内容中的制表符和空白。
        let mut fields = line.splitn(field_count, '\t');
        let done = match fields.next() {
            Some("0") => false,
            Some("1") => true,
            _ => return Err(format!("第 {line_number} 行的完成状态无效")),
        };
        let important = if field_count == 3 {
            false
        } else {
            match fields.next() {
                Some("0") => false,
                Some("1") => true,
                _ => return Err(format!("第 {line_number} 行的重要标记无效")),
            }
        };
        let id = fields
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|id| *id > 0)
            .ok_or_else(|| format!("第 {line_number} 行的编号无效"))?;
        let mut created_at = None;
        let mut due = None;
        let mut images = Vec::new();
        if field_count == 7 {
            let mut next = || {
                fields
                    .next()
                    .ok_or_else(|| format!("第 {line_number} 行缺少字段"))
            };
            let value = next()?;
            if !value.is_empty() {
                created_at = Some(
                    value
                        .parse()
                        .map_err(|_| format!("第 {line_number} 行的创建时间无效"))?,
                );
            }
            let value = next()?;
            if !value.is_empty() {
                due = Some(
                    Due::decode(value)
                        .map_err(|error| format!("第 {line_number} 行的截止时间无效：{error}"))?,
                );
            }
            let value = next()?;
            if !value.is_empty() {
                for image in value.split(',') {
                    if !images::valid_id(image) {
                        return Err(format!("第 {line_number} 行的图片编号无效"));
                    }
                    images.push(image.to_owned());
                }
            }
        }
        let text = fields
            .next()
            .filter(|text| !text.is_empty())
            .ok_or_else(|| format!("第 {line_number} 行缺少待办内容"))?;
        if !seen_ids.insert(id) {
            return Err(format!("第 {line_number} 行使用了重复编号"));
        }
        todos.push(Todo {
            id,
            text: text.to_owned(),
            done,
            important,
            created_at,
            due,
            images,
        });
    }
    Ok(todos)
}

#[cfg(test)]
mod tests;
