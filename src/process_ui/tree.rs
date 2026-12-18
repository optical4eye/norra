use super::{Process, ProcessId};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Default)]
struct Node {
    child: Option<usize>,
    sibling: Option<usize>,
    visited: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Branch {
    pub depth: usize,
    pub has_sibling: bool,
    pub expanded: Option<bool>,
}

#[derive(Default)]
pub(super) struct Tree {
    pub collapsed: HashSet<ProcessId>,
    pub branches: Vec<Branch>,
    by_pid: HashMap<u32, usize>,
    nodes: Vec<Node>,
    stack: Vec<(usize, usize, bool)>,
}

impl Tree {
    // Prepend in reverse sort order so siblings follow the normal table sort.
    pub fn layout(&mut self, processes: &[Process], order: &mut Vec<usize>) {
        self.by_pid.clear();
        self.by_pid
            .extend(processes.iter().enumerate().map(|(i, p)| (p.id.pid, i)));
        self.collapsed.retain(|id| {
            self.by_pid
                .get(&id.pid)
                .is_some_and(|&i| processes[i].id == *id)
        });
        self.nodes.clear();
        self.nodes.resize(processes.len(), Node::default());
        self.branches.clear();
        for &i in order.iter().rev() {
            let process = &processes[i];
            if process.parent_pid != 0
                && let Some(&parent) = self.by_pid.get(&process.parent_pid)
                && parent != i
                && processes[parent].id.started <= process.id.started
            {
                self.nodes[i].sibling = self.nodes[parent].child.replace(i);
            } else {
                self.stack.push((i, 0, true));
            }
        }
        order.clear();
        // Iterative traversal also handles deep chains. A cycle has no root,
        // so start a new traversal for any remaining disconnected component.
        let mut remaining = 0..processes.len();
        loop {
            while let Some((i, depth, visible)) = self.stack.pop() {
                let node = &mut self.nodes[i];
                if node.visited {
                    continue;
                }
                node.visited = true;
                if let Some(next) = node.sibling {
                    self.stack.push((next, depth, visible));
                }
                let expanded = node
                    .child
                    .map(|_| !self.collapsed.contains(&processes[i].id));
                if visible {
                    order.push(i);
                    self.branches.push(Branch {
                        depth,
                        expanded,
                        has_sibling: node.sibling.is_some(),
                    });
                }
                if let Some(child) = node.child {
                    self.stack
                        .push((child, depth + 1, visible && expanded == Some(true)));
                }
            }
            let Some(root) = remaining.find(|&i| !self.nodes[i].visited) else {
                break;
            };
            self.stack.push((root, 0, true));
        }
    }
}
