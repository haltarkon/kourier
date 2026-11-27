//! The grid tree: leaves are groups, splits lay their parts in a row or a column.

use super::GroupId;
use serde::{Deserialize, Serialize};

/// The direction a split lays its parts.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Axis {
    /// Side by side, left to right.
    Row,
    /// One above the other, top to bottom.
    Column,
}

/// An edge of a group.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge4 {
    /// Left.
    Left,
    /// Right.
    Right,
    /// Top.
    Top,
    /// Bottom.
    Bottom,
}

impl Edge4 {
    /// The axis of the split a new group at this edge makes.
    pub fn axis(self) -> Axis {
        match self {
            Edge4::Left | Edge4::Right => Axis::Row,
            Edge4::Top | Edge4::Bottom => Axis::Column,
        }
    }

    /// Whether the new group comes before the old one.
    pub fn before(self) -> bool {
        matches!(self, Edge4::Left | Edge4::Top)
    }
}

/// A node of the grid: a group, or a split of parts with shares that sum to 1. A split inside
/// a split of the same axis is flattened, and a split has at least two parts. (Its saved form
/// is `saved::SavedNode`.)
#[derive(Clone, PartialEq, Debug)]
pub enum Node {
    /// One group.
    Leaf(GroupId),
    /// Parts laid along an axis.
    Split {
        /// The direction.
        axis: Axis,
        /// The parts and their shares of the split's extent.
        parts: Vec<(Node, f64)>,
    },
}

const EPS: f64 = 1e-9;

impl Node {
    /// The groups below this node in reading order.
    pub fn leaves(&self) -> Vec<GroupId> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut Vec<GroupId>) {
        match self {
            Node::Leaf(g) => out.push(*g),
            Node::Split { parts, .. } => parts.iter().for_each(|(n, _)| n.collect(out)),
        }
    }

    /// How many groups stand side by side at most: a group is 1, a row of parts the sum of its
    /// parts, a column of parts the widest of them.
    pub fn across(&self) -> usize {
        match self {
            Node::Leaf(_) => 1,
            Node::Split {
                axis: Axis::Row,
                parts,
            } => parts.iter().map(|(n, _)| n.across()).sum(),
            Node::Split {
                axis: Axis::Column,
                parts,
            } => parts.iter().map(|(n, _)| n.across()).max().unwrap_or(1),
        }
    }

    /// Checks the shape rules of a node (shares, parts, flattening).
    pub(crate) fn check(&self) -> Result<(), String> {
        let Node::Split { axis, parts } = self else {
            return Ok(());
        };
        if parts.len() < 2 {
            return Err("a split with fewer than two parts".into());
        }
        let mut sum = 0.0;
        for (n, s) in parts {
            if !s.is_finite() || *s <= 0.0 {
                return Err(format!("share {s} is not positive"));
            }
            sum += s;
            if matches!(n, Node::Split { axis: a2, .. } if a2 == axis) {
                return Err("a split inside a split of the same axis".into());
            }
            n.check()?;
        }
        if (sum - 1.0).abs() > 1e-6 {
            return Err(format!("shares sum to {sum}"));
        }
        Ok(())
    }

    /// The part list of the split at a path of child indexes.
    pub(crate) fn split_at_mut(&mut self, path: &[u32]) -> Option<&mut Vec<(Node, f64)>> {
        match (self, path.split_first()) {
            (Node::Split { parts, .. }, None) => Some(parts),
            (Node::Split { parts, .. }, Some((i, rest))) => {
                parts.get_mut(*i as usize)?.0.split_at_mut(rest)
            }
            (Node::Leaf(_), _) => None,
        }
    }

    /// Puts `new` at `edge` of the leaf `target`: a sibling in a split of the right axis (the
    /// new part takes half of the target's share) or a new split in the target's place.
    pub(crate) fn insert_at_edge(&mut self, target: GroupId, new: GroupId, edge: Edge4) -> bool {
        match self {
            Node::Leaf(g) if *g == target => {
                let old = Node::Leaf(target);
                let nw = Node::Leaf(new);
                let parts = if edge.before() {
                    vec![(nw, 0.5), (old, 0.5)]
                } else {
                    vec![(old, 0.5), (nw, 0.5)]
                };
                *self = Node::Split {
                    axis: edge.axis(),
                    parts,
                };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { axis, parts } => {
                for i in 0..parts.len() {
                    if *axis == edge.axis() && matches!(parts[i].0, Node::Leaf(g) if g == target) {
                        let half = parts[i].1 / 2.0;
                        parts[i].1 = half;
                        let at = if edge.before() { i } else { i + 1 };
                        parts.insert(at, (Node::Leaf(new), half));
                        return true;
                    }
                    if parts[i].0.insert_at_edge(target, new, edge) {
                        return true;
                    }
                }
                false
            }
        }
    }

    /// Removes the leaf `g` (never the root leaf: the caller keeps the last group). Its share
    /// goes to the previous sibling, else the next one; a split left with one part collapses.
    pub(crate) fn remove_leaf(&mut self, g: GroupId) -> bool {
        let Node::Split { parts, .. } = self else {
            return false;
        };
        let found = if let Some(i) = parts
            .iter()
            .position(|(n, _)| matches!(n, Node::Leaf(l) if *l == g))
        {
            let (_, share) = parts.remove(i);
            let to = if i > 0 { i - 1 } else { 0 };
            if let Some(p) = parts.get_mut(to) {
                p.1 += share;
            }
            true
        } else {
            parts.iter_mut().any(|(n, _)| n.remove_leaf(g))
        };
        if found {
            self.normalize();
        }
        found
    }

    /// Exchanges two leaves, shares stay where they are.
    pub(crate) fn swap_leaves(&mut self, a: GroupId, b: GroupId) {
        match self {
            Node::Leaf(g) => {
                if *g == a {
                    *g = b;
                } else if *g == b {
                    *g = a;
                }
            }
            Node::Split { parts, .. } => parts.iter_mut().for_each(|(n, _)| n.swap_leaves(a, b)),
        }
    }

    /// Flattens same-axis splits, collapses one-part splits, and makes the shares sum to 1
    /// (left bit for bit as they are when they already do).
    pub(crate) fn normalize(&mut self) {
        let Node::Split { axis, parts } = self else {
            return;
        };
        let axis = *axis;
        let old = std::mem::take(parts);
        let mut out: Vec<(Node, f64)> = Vec::with_capacity(old.len());
        for (mut n, s) in old {
            n.normalize();
            match n {
                Node::Split {
                    axis: a2,
                    parts: p2,
                } if a2 == axis => out.extend(p2.into_iter().map(|(n2, s2)| (n2, s * s2))),
                other => out.push((other, s)),
            }
        }
        fix_shares(&mut out);
        if out.len() == 1 {
            *self = out.pop().expect("one part").0;
        } else {
            *self = Node::Split { axis, parts: out };
        }
    }
}

/// Makes shares finite, positive and summing to 1: equal when any is unusable, scaled when the
/// sum is off, untouched when already right.
pub(crate) fn fix_shares(parts: &mut [(Node, f64)]) {
    if parts.is_empty() {
        return;
    }
    if parts.iter().any(|(_, s)| !s.is_finite() || *s <= 0.0) {
        let eq = 1.0 / parts.len() as f64;
        parts.iter_mut().for_each(|(_, s)| *s = eq);
        return;
    }
    let sum: f64 = parts.iter().map(|(_, s)| s).sum();
    if (sum - 1.0).abs() > EPS {
        parts.iter_mut().for_each(|(_, s)| *s /= sum);
    }
}
