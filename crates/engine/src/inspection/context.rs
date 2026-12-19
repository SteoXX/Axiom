//! A single independent turn covers every file and their integration. Stable
//! ordinal numbers refer to entries in this exact operation's packet only.
use super::*;

/// Axiom policy, measured after encoding. This is not a provider capability.
pub const MAX_REVIEW_INPUT: usize = 128 * 1024;
const MAX_ECHO: usize = 256 * 1024;
const RESPONSE_RESERVE: u64 = 8192;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct File {
    pub id: usize,
    pub repository: RepositoryId,
    pub path: String,
    pub owner: TaskId,
    /// Half-open UTF-8 byte range in the unescaped repository patch.
    pub start: usize,
    pub end: usize,
    pub hunks: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Context {
    pub files: Vec<File>,
    pub input_bytes: usize,
    pub echo_bytes: usize,
    pub patch_bytes: usize,
    pub turns: u16,
    /// USD millionths for the requested turn, if the selected route supplies it.
    pub cost_micros: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Coverage {
    pub files: Vec<usize>,
    pub integration: String,
}

impl Candidate {
    /// Use the exact names from Git. A repeated header, an unmatched path or
    /// any gap in the partition is a hard stop, even on a passing checkout.
    fn partition(&self) -> Result<Vec<File>, Error> {
        let mut files = vec![];
        for (&repository, change) in &self.changes {
            let mut expected = change
                .owners
                .iter()
                .map(|(path, owner)| (format!("diff --git a/{path} b/{path}"), (path, owner)))
                .collect::<BTreeMap<_, _>>();
            let mut start = 0;
            for end in change
                .diff
                .match_indices("\ndiff --git ")
                .map(|(i, _)| i + 1)
                .chain(std::iter::once(change.diff.len()))
            {
                if start == end {
                    continue;
                }
                let section = &change.diff[start..end];
                let header = section.lines().next().ok_or(Error::InvalidCandidate)?;
                let (path, owner) = expected.remove(header).ok_or(Error::InvalidCandidate)?;
                files.push(File {
                    id: 0,
                    repository,
                    path: path.clone(),
                    owner: owner.clone(),
                    start,
                    end,
                    hunks: section.lines().filter(|l| l.starts_with("@@ ")).count(),
                });
                start = end;
            }
            if !expected.is_empty() {
                return Err(Error::InvalidCandidate);
            }
        }
        // Keep related work adjacent across the whole patch. The byte ranges
        // still point at Git's original order, including configured orderfiles.
        files.sort_by(|a, b| {
            (&a.repository, &a.owner, &a.path).cmp(&(&b.repository, &b.owner, &b.path))
        });
        for (i, file) in files.iter_mut().enumerate() {
            file.id = i + 1;
        }
        Ok(files)
    }
}

impl Job {
    /// Build before provider discovery or a turn reservation. Do not retain
    /// an older estimate when a candidate or prior finding changes.
    pub fn prepare(&mut self) -> Result<(), Error> {
        self.context = None;
        self.packet.candidate.validate()?;
        let (context, _) = self.measured()?;
        self.context = Some(context);
        Ok(())
    }

    pub(super) fn measured(&self) -> Result<(Context, String), Error> {
        let candidate = &self.packet.candidate;
        let patch_bytes = candidate
            .changes
            .values()
            .map(|c| c.diff.len())
            .sum::<usize>();
        if patch_bytes > MAX_REVIEW_INPUT {
            return Err(Error::ReviewTooLarge);
        }
        let files = candidate.partition()?;
        let prompt = self.render(Some(&files));
        let input_bytes = prompt.len();
        if input_bytes > MAX_REVIEW_INPUT {
            return Err(Error::ReviewTooLarge);
        }
        let echo_bytes = serde_json::to_vec(&prompt)
            .map_err(|_| Error::InvalidInput)?
            .len();
        let route = self
            .routing
            .as_ref()
            .and_then(|d| d.alternatives.iter().find(|a| Some(a.model) == d.chosen))
            .map(|a| &a.candidate);
        // Budget one token per input byte plus room for a structured answer
        // when a context measurement exists. Never invent a provider limit.
        if echo_bytes > MAX_ECHO
            || route
                .and_then(|c| c.context_tokens)
                .is_some_and(|max| input_bytes as u64 + RESPONSE_RESERVE > max)
        {
            return Err(Error::ReviewTooLarge);
        }
        Ok((
            Context {
                files,
                input_bytes,
                echo_bytes,
                patch_bytes,
                turns: 1,
                cost_micros: route.and_then(|c| c.cost_micros).map(|m| m.value),
            },
            prompt,
        ))
    }

    pub fn covers(&self, report: &Report) -> bool {
        if report.vector != self.packet.candidate.vector {
            return false;
        }
        match (&self.context, &report.coverage) {
            (None, None) => true, // legacy receipt, exact original prompt checked by T3
            (Some(context), Some(coverage)) => {
                planning::valid_input(&coverage.integration)
                    && !context.files.is_empty()
                    && coverage
                        .files
                        .iter()
                        .copied()
                        .eq(context.files.iter().map(|file| file.id))
            }
            _ => false,
        }
    }

    pub fn assess(&self, report: Report) -> Result<Vec<Finding>, Error> {
        self.prompt()?;
        if !self.covers(&report) {
            return Err(Error::InvalidInput);
        }
        self.packet.assess(report)
    }
}
