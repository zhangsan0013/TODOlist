use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;

const FILE_HEADER: &str = "TODOLIST_V1";
const OLD_HEADER: &str = "MINIMAL_TODO_V1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Todo {
    pub id: u64,
    pub text: String,
    pub done: bool,
    pub important: bool,
}

pub struct TodoStore {
    path: PathBuf,
    todos: Vec<Todo>,
    next_id: u64,
    last_deleted: Option<(Todo, usize)>,
}

impl TodoStore {
    pub fn load(base: PathBuf) -> Result<Self, String> {
        let path = base.join("TODOList").join("todos.txt");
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
            todos,
            next_id,
            last_deleted: None,
        })
    }

    pub fn todos(&self) -> &[Todo] {
        &self.todos
    }

    pub fn completed_count(&self) -> usize {
        self.todos.iter().filter(|todo| todo.done).count()
    }

    pub fn can_undo(&self) -> bool {
        self.last_deleted.is_some()
    }

    pub fn add(&mut self, text: String, important: bool) -> Result<u64, String> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or("待办编号已耗尽")?;
        self.todos.insert(
            0,
            Todo {
                id,
                text,
                done: false,
                important,
            },
        );
        let old_undo = self.last_deleted.take();
        if let Err(error) = self.save() {
            self.todos.remove(0);
            self.next_id = id;
            self.last_deleted = old_undo;
            return Err(error);
        }
        Ok(id)
    }

    pub fn toggle(&mut self, id: u64) -> Result<(), String> {
        self.update(id, |todo| todo.done = !todo.done)
    }

    pub fn toggle_important(&mut self, id: u64) -> Result<(), String> {
        self.update(id, |todo| todo.important = !todo.important)
    }

    pub fn edit(&mut self, id: u64, text: String) -> Result<(), String> {
        self.update(id, |todo| todo.text = text)
    }

    fn update(&mut self, id: u64, change: impl FnOnce(&mut Todo)) -> Result<(), String> {
        let index = self
            .todos
            .iter()
            .position(|todo| todo.id == id)
            .ok_or_else(|| format!("找不到待办 {id}"))?;
        let previous = self.todos[index].clone();
        change(&mut self.todos[index]);
        if let Err(error) = self.save() {
            self.todos[index] = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn remove(&mut self, id: u64) -> Result<(), String> {
        let Some(index) = self.todos.iter().position(|todo| todo.id == id) else {
            return Ok(());
        };
        let old_undo = self.last_deleted.take();
        let removed = self.todos.remove(index);
        self.last_deleted = Some((removed.clone(), index));
        if let Err(error) = self.save() {
            self.todos.insert(index, removed);
            self.last_deleted = old_undo;
            return Err(error);
        }
        Ok(())
    }

    pub fn undo_remove(&mut self) -> Result<Option<u64>, String> {
        let Some((todo, index)) = self.last_deleted.clone() else {
            return Ok(None);
        };
        let id = todo.id;
        let insert_at = index.min(self.todos.len());
        self.todos.insert(insert_at, todo);
        if let Err(error) = self.save() {
            self.todos.remove(insert_at);
            return Err(error);
        }
        self.last_deleted = None;
        Ok(Some(id))
    }

    fn save(&self) -> Result<(), String> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| "数据文件没有有效的父目录".to_owned())?;
        fs::create_dir_all(parent)
            .map_err(|error| format!("无法创建数据目录 {}：{error}", parent.display()))?;

        let temporary = self.path.with_extension("tmp");
        let write_result = (|| -> io::Result<()> {
            let mut file = File::create(&temporary)?;
            file.write_all(encode(&self.todos).as_bytes())?;
            file.sync_all()?;
            fs::rename(&temporary, &self.path)
        })();
        if let Err(error) = write_result {
            let _ = fs::remove_file(&temporary);
            return Err(format!("无法保存数据文件 {}：{error}", self.path.display()));
        }
        Ok(())
    }
}

pub fn data_directory() -> Result<PathBuf, String> {
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .ok_or_else(|| "系统没有提供 LOCALAPPDATA 或 APPDATA 目录".to_owned())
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
        output.push_str(&todo.text);
        output.push('\n');
    }
    output
}

fn decode(contents: &str) -> Result<Vec<Todo>, String> {
    let mut lines = contents.lines();
    let legacy = match lines.next() {
        Some(FILE_HEADER) => false,
        Some(OLD_HEADER) => true,
        _ => return Err("文件格式不受支持".to_owned()),
    };

    let mut todos = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    for (offset, line) in lines.enumerate() {
        let line_number = offset + 2;
        let mut fields = line.splitn(if legacy { 3 } else { 4 }, '\t');
        let done = match fields.next() {
            Some("0") => false,
            Some("1") => true,
            _ => return Err(format!("第 {line_number} 行的完成状态无效")),
        };
        let important = if legacy {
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
        });
    }
    Ok(todos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_preserves_unicode_and_order() {
        let todos = vec![
            Todo {
                id: 3,
                text: "给妈妈打电话".to_owned(),
                done: false,
                important: true,
            },
            Todo {
                id: 2,
                text: "Buy milk".to_owned(),
                done: true,
                important: false,
            },
        ];
        assert_eq!(decode(&encode(&todos)).unwrap(), todos);
    }

    #[test]
    fn malformed_files_are_rejected() {
        assert!(decode("wrong header\n").is_err());
        assert!(decode("MINIMAL_TODO_V1\n2\t1\tbad status\n").is_err());
        assert!(decode("MINIMAL_TODO_V1\n0\t1\tfirst\n0\t1\tduplicate\n").is_err());
    }

    #[test]
    fn old_list_is_imported_and_the_new_file_takes_precedence() {
        let root = std::env::temp_dir().join(format!("todolist-import-{}", std::process::id()));
        let old = root.join("MinimalTodo/todos.txt");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        let original = "MINIMAL_TODO_V1\n1\t7\t旧事项\n";
        fs::write(&old, original).unwrap();
        let mut store = TodoStore::load(root.clone()).unwrap();
        assert!(!store.todos()[0].important);
        store.edit(7, "新内容".into()).unwrap();
        store.toggle_important(7).unwrap();
        store.remove(7).unwrap();
        assert_eq!(store.undo_remove().unwrap(), Some(7));
        let id = store.add("整理笔记".into(), true).unwrap();
        store.toggle(id).unwrap();
        assert_eq!(id, 8);
        let reloaded = TodoStore::load(root.clone()).unwrap();
        assert_eq!(reloaded.todos(), store.todos());
        assert!(reloaded
            .todos()
            .iter()
            .all(|todo| todo.done && todo.important));
        assert_eq!(reloaded.todos()[1].text, "新内容");
        assert_eq!(fs::read_to_string(old).unwrap(), original);
        fs::write(&store.path, "TODOLIST_V1\n0\t?\t4\ttest\n").unwrap();
        assert!(TodoStore::load(root.clone())
            .err()
            .unwrap()
            .contains("第 2 行"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_changes_leave_the_list_intact() {
        let root = std::env::temp_dir().join(format!("todolist-rollback-{}", std::process::id()));
        let mut store = TodoStore::load(root.clone()).unwrap();
        let id = store.add("保留原文".into(), false).unwrap();
        let before = store.todos().to_vec();
        fs::create_dir(store.path.with_extension("tmp")).unwrap();
        assert!(store.edit(id, "新内容".into()).is_err());
        assert!(store.toggle_important(id).is_err());
        assert!(store.toggle(id).is_err());
        assert_eq!(store.todos(), before);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn input_is_trimmed_and_collapsed_to_one_line() {
        assert_eq!(
            normalize_input("  买牛奶\r\n\t 和面包  "),
            Some("买牛奶 和面包".to_owned())
        );
        assert_eq!(normalize_input(" \r\n\t "), None);
    }
}
