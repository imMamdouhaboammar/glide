//! Task store for multi-step desktop workflows.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    Pending,
    Active,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskItem {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
}

#[derive(Debug, Default)]
pub struct TaskStore {
    items: Vec<TaskItem>,
    next_id: usize,
}

impl TaskStore {
    pub fn add(&mut self, title: impl Into<String>) -> TaskItem {
        self.next_id += 1;
        let item = TaskItem {
            id: format!("t{}", self.next_id),
            title: title.into(),
            status: TaskStatus::Pending,
        };
        self.items.push(item.clone());
        item
    }

    pub fn activate(&mut self, id: &str) -> bool {
        let mut found = false;
        for item in &mut self.items {
            if item.id == id {
                item.status = TaskStatus::Active;
                found = true;
            } else if item.status == TaskStatus::Active {
                item.status = TaskStatus::Pending;
            }
        }
        found
    }

    pub fn complete(&mut self, id: &str) -> bool {
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
            item.status = TaskStatus::Done;
            return true;
        }
        false
    }

    pub fn list(&self) -> &[TaskItem] {
        &self.items
    }
}
