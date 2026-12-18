//! An engine-managed child can spend only capacity transferred by its parent.
//! A grant is deliberately neither cloneable nor deserializable.
use super::{Definition, Error, Pin, Tool};
use crate::planning::contains;
use std::collections::BTreeSet;

#[derive(Debug)]
pub struct Grant {
    pub(crate) depth: u16,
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
