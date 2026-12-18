//! An engine-managed child can spend only capacity transferred by its parent.
//! A grant is deliberately neither cloneable nor deserializable.
use super::{Definition, Error, Pin, Tool};
use crate::planning::contains;
use std::collections::BTreeSet;

#[derive(Debug)]
pub struct Grant {
    depth: u16,
    remaining: u16,
    timeout_secs: u32,
    tools: BTreeSet<Tool>,
    skills: BTreeSet<String>,
    mcp: BTreeSet<String>,
    files: BTreeSet<String>,
    target: super::Target,
    billing: super::Billing,
}

impl Grant {
    /// The project policy comes from the approved execution context, never
    /// the model. The initial operation consumes one launch.
    pub fn root(project: &Definition, selected: &Pin) -> Result<Self, Error> {
        project.validate()?;
        let mut grant = Self {
            depth: project.depth,
            remaining: project.budget,
            timeout_secs: project.timeout_secs,
            tools: project.tools.clone(),
            skills: project.skills.iter().cloned().collect(),
            mcp: project.mcp.iter().cloned().collect(),
            files: if project.files.is_empty() {
                [".".to_owned()].into()
            } else {
                project.files.iter().cloned().collect()
            },
            billing: project.billing,
            target: project.target,
        };
        grant = grant.intersect(selected)?;
        grant.remaining = grant.remaining.checked_sub(1).ok_or(Error::Budget)?;
        Ok(grant)
    }

    /// Count an entire managed subtree against the same immutable worker
    /// profile. The approved writer prefixes, never the request's broader
    /// repository roots, are the most a descendant may be granted.
    pub(crate) fn reserve_tree(
        selected: &Pin,
        writes: &[String],
        live_depth: u16,
        spent: u64,
        descendants: u16,
        depth: u16,
    ) -> Result<(), Error> {
        let project = Self {
            depth: live_depth,
            remaining: u16::MAX,
            timeout_secs: 30,
            tools: Tool::ALL.into(),
            skills: BTreeSet::new(),
            mcp: BTreeSet::new(),
            files: writes.iter().cloned().collect(),
            billing: super::Billing::Subscription,
            target: super::Target::Local,
        };
        let mut root = project.intersect(selected)?;
        if depth > root.depth {
            return Err(Error::Depth);
        }
        let charge = spent
            .checked_add(1)
            .and_then(|n| u16::try_from(n).ok())
            .ok_or(Error::Budget)?;
        root.remaining = root.remaining.checked_sub(charge).ok_or(Error::Budget)?;
        // A managed reservation names an aggregate, not individual nodes.
        // Transfer its entire allowance at once under the same child policy.
        let child = root.delegate(selected, descendants)?;
        if child.files.is_empty() || !child.tools.contains(&Tool::Write) {
            return Err(Error::Unsupported);
        }
        Ok(())
    }

    fn intersect(&self, selected: &Pin) -> Result<Self, Error> {
        let d = &selected.profile.definition;
        d.validate()?;
        if self.target != d.target || self.billing != d.billing {
            return Err(Error::Unsupported);
        }
        let mut files = BTreeSet::new();
        if d.files.is_empty() {
            files.clone_from(&self.files);
        } else {
            for root in &self.files {
                for child in &d.files {
                    if contains(root, child) {
                        files.insert(child.clone());
                    } else if contains(child, root) {
                        files.insert(root.clone());
                    }
                }
            }
        }
        Ok(Self {
            depth: self.depth.min(selected.depth).min(d.depth),
            remaining: self.remaining.min(d.budget),
            timeout_secs: self.timeout_secs.min(d.timeout_secs),
            tools: self.tools.intersection(&d.tools).copied().collect(),
            skills: d
                .skills
                .iter()
                .filter(|s| self.skills.contains(*s))
                .cloned()
                .collect(),
            mcp: d
                .mcp
                .iter()
                .filter(|s| self.mcp.contains(*s))
                .cloned()
                .collect(),
            files,
            target: self.target,
            billing: self.billing,
        })
    }

    /// Transfer an explicit number of launches, including this child. No
    /// sibling can reuse the transfer after an uncertain launch.
    pub fn delegate(&mut self, selected: &Pin, launches: u16) -> Result<Self, Error> {
        let depth = self.depth.checked_sub(1).ok_or(Error::Depth)?;
        let mut child = self.intersect(selected)?;
        if launches == 0 || launches > child.remaining {
            return Err(Error::Budget);
        }
        self.remaining -= launches;
        child.remaining = launches - 1;
        child.depth = depth.min(child.depth);
        Ok(child)
    }

    pub fn remaining(&self) -> u16 {
        self.remaining
    }
    pub fn depth(&self) -> u16 {
        self.depth
    }
    pub fn timeout_secs(&self) -> u32 {
        self.timeout_secs
    }
    pub fn tools(&self) -> &BTreeSet<Tool> {
        &self.tools
    }
    pub fn skills(&self) -> &BTreeSet<String> {
        &self.skills
    }
    pub fn mcp(&self) -> &BTreeSet<String> {
        &self.mcp
    }
    /// Empty here means no path survived the intersection.
    pub fn files(&self) -> &BTreeSet<String> {
        &self.files
    }
}
