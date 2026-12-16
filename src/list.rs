use crate::store::Todo;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Pending,
    Important,
    Done,
}

impl Filter {
    pub const ALL: [Self; 4] = [Self::All, Self::Pending, Self::Important, Self::Done];

    pub fn title(self) -> &'static str {
        match self {
            Self::All => "全部待办",
            Self::Pending => "待完成",
            Self::Important => "重要事项",
            Self::Done => "已完成",
        }
    }
}

#[derive(Default)]
pub struct ListView {
    pub indices: Vec<usize>,
    pub counts: [usize; 4],
}

impl ListView {
    // 分类计数与可见行使用同一批搜索结果。仅在数据或筛选条件变化时重建。
    pub fn new(todos: &[Todo], filter: Filter, query: &str) -> Self {
        let mut view = Self::default();
        let query = query.trim().to_lowercase();
        for (index, todo) in todos.iter().enumerate() {
            if !query.is_empty() && !todo.text.to_lowercase().contains(&query) {
                continue;
            }
            let matches = [true, !todo.done, todo.important, todo.done];
            for (count, matched) in view.counts.iter_mut().zip(matches) {
                *count += usize::from(matched);
            }
            if matches[filter as usize] {
                view.indices.push(index);
            }
        }
        view.indices.sort_by_key(|&index| {
            let todo = &todos[index];
            (todo.done, !todo.important)
        });
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Todo> {
        [
            ("学习 Rust", false, false),
            ("Rust 笔记", true, true),
            ("整理资料", false, true),
            ("安装 RUST", false, false),
            ("复习笔记", true, false),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (text, done, important))| Todo {
            id: i as u64 + 1,
            text: text.to_owned(),
            done,
            important,
            created_at: None,
            due: None,
            images: Vec::new(),
        })
        .collect()
    }

    #[test]
    fn pending_then_important_with_stable_order() {
        let todos = sample();
        let view = ListView::new(&todos, Filter::All, "");
        assert_eq!(view.indices, [2, 0, 3, 1, 4]);
        assert_eq!(view.counts, [5, 3, 2, 2]);
        assert_eq!(ListView::new(&todos, Filter::Important, "").indices, [2, 1]);
    }

    #[test]
    fn search_and_status_share_the_same_counts() {
        let todos = sample();
        let view = ListView::new(&todos, Filter::Pending, "  rUsT ");
        assert_eq!(view.indices, [0, 3]);
        assert_eq!(view.counts, [3, 2, 1, 1]);
        assert_eq!(ListView::new(&todos, Filter::Done, "笔记").indices, [1, 4]);
        assert!(ListView::new(&todos, Filter::All, "出差")
            .indices
            .is_empty());
    }
}
