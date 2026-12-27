use super::*;
use std::collections::{HashSet, VecDeque};

impl MissionGraph {
    pub(super) fn new(
        title: String,
        stage: Option<String>,
        missions: &[Mission],
        rows: &[usize],
        catalog: &Catalog,
    ) -> Self {
        let indices: HashMap<_, _> = rows
            .iter()
            .enumerate()
            .map(|(node, &row)| (missions[row].quest_id, node))
            .collect();
        let mut edges = Vec::new();
        let nodes = rows
            .iter()
            .enumerate()
            .map(|(node, &row)| {
                edges.extend(
                    catalog.mission_previous[&missions[row].quest_id]
                        .iter()
                        .filter_map(|id| indices.get(id).copied().map(|parent| (parent, node))),
                );
                Node {
                    row,
                    position: Pos2::ZERO,
                    state: NodeState::Open,
                }
            })
            .collect();
        Self {
            title,
            stage,
            nodes,
            edges,
            groups: Vec::new(),
            extent: Vec2::ZERO,
            pan: None,
            drag: None,
        }
    }

    pub(super) fn layout_department(
        &mut self,
        missions: &[Mission],
        catalog: &Catalog,
        is_open: impl Fn(u64) -> bool,
    ) {
        let positions: Option<Vec<_>> = self
            .nodes
            .iter()
            .map(|node| catalog.mission_layout.get(&missions[node.row].quest_id))
            .collect();
        let positions: Vec<(usize, f32)> = if let Some(points) = positions {
            let top = points.iter().map(|p| p.y).min().unwrap_or(0);
            points
                .into_iter()
                .map(|p| {
                    (
                        p.column,
                        (p.y as f32 - top as f32) * NODE_SIZE.y / GAME_CARD_HEIGHT,
                    )
                })
                .collect()
        } else {
            let main: Vec<_> = self
                .nodes
                .iter()
                .map(|node| missions[node.row].quest_type == catalog.rules.main_type)
                .collect();
            department_positions(&main, &self.edges)
                .into_iter()
                .map(|(column, lane)| (column, lane as f32 * ROW_STEP * 0.5))
                .collect()
        };
        let columns = positions
            .iter()
            .map(|&(column, _)| column + 1)
            .max()
            .unwrap_or(0);
        let mut widths = vec![LOCKED_NODE_SIZE.x; columns];
        for (node, &(column, _)) in self.nodes.iter_mut().zip(&positions) {
            node.state = if is_open(missions[node.row].quest_id) {
                NodeState::Open
            } else {
                NodeState::CompactLock
            };
            widths[column] = widths[column].max(node.size().x);
        }
        let mut left = MARGIN;
        let starts: Vec<_> = widths
            .iter()
            .map(|width| {
                let start = left;
                left += width + COLUMN_GAP;
                start
            })
            .collect();
        for (node, (column, y)) in self.nodes.iter_mut().zip(positions) {
            let size = node.size();
            node.position = pos2(
                starts[column] + (widths[column] - size.x) * 0.5,
                MARGIN + y + (NODE_SIZE.y - size.y) * 0.5,
            );
        }
    }

    pub(super) fn layout_season(&mut self, app: &OverlayApp) {
        let missions = app.missions();
        for node in &mut self.nodes {
            node.state = if app.mission_open(missions[node.row].quest_id) {
                NodeState::Open
            } else {
                NodeState::Locked
            };
        }
        if app.season_section == SeasonSection::Fate {
            let nodes: Vec<_> = (0..self.nodes.len()).collect();
            self.add_group("운명의 계약", None, None, &nodes, None);
            return;
        }
        let positions: Vec<_> = self
            .nodes
            .iter()
            .map(|node| app.catalog.mission_layout.get(&missions[node.row].quest_id))
            .collect();
        let column = |&i: &usize| positions[i].map(|p| p.column);
        let indices: HashMap<_, _> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(node, item)| (missions[item.row].quest_id, node))
            .collect();
        let mut placed = HashSet::new();
        for entry in app
            .catalog
            .data
            .season_menu
            .iter()
            .filter(|entry| entry.kind == "group")
        {
            let quests: Vec<u64> = serde_json::from_str(&entry.quest_ids).unwrap_or_default();
            let mut nodes: Vec<_> = quests
                .iter()
                .filter_map(|id| indices.get(id).copied())
                .filter(|node| placed.insert(*node))
                .collect();
            nodes.sort_by_key(column);
            let Some(&first) = nodes.first() else {
                continue;
            };
            let title = preferred(&entry.ko_name, &entry.cn_name, "시즌 임무");
            let badge = entry
                .cn_title
                .as_ref()
                .map(|_| app.mission_tag(Tab::Season, &missions[self.nodes[first].row]));
            let count = if entry.cn_title.as_deref() == Some(app.catalog.rules.season_main.as_str())
            {
                Some((MissionIcon::Diamond, quests.len() as u64))
            } else if entry.required_stars > 0 {
                Some((MissionIcon::Star, entry.required_stars))
            } else {
                None
            };
            let position = positions[first].filter(|_| self.stage.is_some()).map(|p| {
                p.y as f32 * NODE_SIZE.y / GAME_CARD_HEIGHT - (GROUP_SIZE.y - NODE_SIZE.y) * 0.5
            });
            self.add_group(title, badge, count, &nodes, position);
        }
        for (title, rows) in app.mission_groups() {
            let mut nodes: Vec<_> = rows
                .into_iter()
                .filter_map(|row| indices.get(&missions[row].quest_id).copied())
                .filter(|node| placed.insert(*node))
                .collect();
            nodes.sort_by_key(column);
            self.add_group(&title, None, None, &nodes, None);
        }
        self.groups.sort_by(|a, b| a.top.total_cmp(&b.top));
    }

    fn add_group(
        &mut self,
        title: &str,
        badge: Option<(String, Color32)>,
        count: Option<(MissionIcon, u64)>,
        nodes: &[usize],
        position: Option<f32>,
    ) {
        let Some(&first) = nodes.first() else {
            return;
        };
        let start = MARGIN + 12.0;
        let top = match (position, self.groups.last()) {
            (Some(y), _) => start + y,
            (None, Some(previous)) => {
                previous.top
                    + GROUP_ROW_STEP
                    + if previous.is_main() {
                        MAIN_ROW_GAP
                    } else {
                        0.0
                    }
            }
            (None, None) => start,
        };
        let group = Group {
            title: title.into(),
            badge,
            count,
            first,
            top,
        };
        let mut x = MARGIN + GROUP_SIZE.x + GROUP_GAP;
        for &index in nodes {
            let node = &mut self.nodes[index];
            if group.is_main() && node.state == NodeState::Locked {
                node.state = NodeState::CompactLock;
            }
            let size = node.size();
            node.position = pos2(x, top + (GROUP_SIZE.y - size.y) * 0.5);
            x += size.x + COLUMN_GAP;
        }
        self.groups.push(group);
    }

    pub(super) fn finish_layout(&mut self) {
        self.extent = self.nodes.iter().fold(Vec2::ZERO, |extent, node| {
            extent.max(node.position.to_vec2() + node.size() + Vec2::splat(MARGIN))
        });
        if let Some(group) = self.groups.last() {
            self.extent.y = self.extent.y.max(group.top + GROUP_SIZE.y + MARGIN);
        }
    }
}

fn department_positions(main: &[bool], edges: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let count = main.len();
    let mut children = vec![Vec::new(); count];
    let mut parents = vec![Vec::new(); count];
    for &(from, to) in edges {
        children[from].push(to);
        parents[to].push(from);
    }
    for siblings in &mut children {
        siblings.sort_by_key(|&node| (!main[node], node));
    }
    let mut remaining: Vec<_> = parents.iter().map(Vec::len).collect();
    let mut ready: VecDeque<_> = (0..count).filter(|&node| remaining[node] == 0).collect();
    let mut columns = vec![0; count];
    while let Some(node) = ready.pop_front() {
        for &child in &children[node] {
            columns[child] = columns[child].max(columns[node] + 1);
            remaining[child] -= 1;
            if remaining[child] == 0 {
                ready.push_back(child);
            }
        }
    }
    let mut order: Vec<_> = (0..count).collect();
    order.sort_by_key(|&node| (columns[node], !main[node], node));
    let mut occupied = HashSet::new();
    let mut positions = vec![(0, 0_i32); count];
    for node in order {
        let column = columns[node];
        let desired = parents[node]
            .iter()
            .copied()
            .filter(|&parent| columns[parent] < column)
            .max_by_key(|&parent| columns[parent])
            .map_or(0, |parent| {
                let siblings = &children[parent];
                let index = siblings
                    .iter()
                    .position(|&child| child == node)
                    .unwrap_or(0) as i32;
                positions[parent].1 + 2 * index - (siblings.len() as i32 - 1)
            });
        let lane = (0..)
            .flat_map(|distance| [desired + distance, desired - distance])
            .find(|&lane| (lane - 1..=lane + 1).all(|near| !occupied.contains(&(column, near))))
            .unwrap();
        occupied.insert((column, lane));
        positions[node] = (column, lane);
    }
    let top = positions.iter().map(|&(_, lane)| lane).min().unwrap_or(0);
    positions
        .into_iter()
        .map(|(column, lane)| (column, (lane - top) as usize))
        .collect()
}
