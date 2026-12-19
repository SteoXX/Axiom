//! Local, data-only alternatives. No external URL, markup or provider call.
use super::{Action, Error, Field, Product, Proposal, Status};
use crate::planning::valid_input;
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use std::io::Cursor;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Layout {
    Sidebar,
    Board,
    Focus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Palette {
    Ocean,
    Forest,
    Plum,
}

impl Palette {
    /// Background, text and accent for the preview and the implementation.
    pub fn colors(self) -> [&'static str; 3] {
        match self {
            Self::Ocean => ["#edf6ff", "#0b2643", "#1451a3"],
            Self::Forest => ["#eef7ef", "#122f24", "#126444"],
            Self::Plum => ["#faf1fa", "#381e3f", "#833877"],
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Concept {
    pub layout: Layout,
    pub palette: Palette,
    pub title: String,
    pub sections: Vec<String>,
    pub action: String,
    pub annotation: String,
    pub rejection: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Design {
    pub revision: i64,
    pub style: String,
    /// Only a re-encoded raster preview. Never retain the source path or metadata.
    pub image: Option<String>,
    pub concepts: Vec<Concept>,
    pub accepted: Option<usize>,
}

fn preview(bytes: Vec<u8>) -> Result<String, Error> {
    if bytes.len() > 1024 * 1024 {
        return Err(Error::Invalid);
    }
    let format = image::guess_format(&bytes).map_err(|_| Error::Invalid)?;
    if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg) {
        return Err(Error::Invalid);
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|_| Error::Invalid)?;
    let mut png = Cursor::new(Vec::new());
    let raster = if decoded.width().max(decoded.height()) > 480 {
        decoded.thumbnail(480, 480)
    } else {
        decoded
    };
    raster
        .to_rgba8()
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|_| Error::Invalid)?;
    Ok(format!(
        "data:image/png;base64,{}",
        STANDARD.encode(png.into_inner())
    ))
}

// Preview labels are deliberately short. Store exactly what is displayed
// so execution and QA use the same text without any further clipping.
fn label(text: &str, bytes: usize) -> String {
    if text.len() <= bytes {
        return text.to_owned();
    }
    let prefix = &text[..text.floor_char_boundary(bytes - "…".len())];
    let whole = prefix
        .rsplit_once(char::is_whitespace)
        .map_or(prefix, |(words, _)| words);
    format!("{}…", whole.trim_end())
}

impl Product {
    pub(super) fn concepts(&self, proposal: &Proposal) -> Vec<Concept> {
        let title = label(self.brief.get(Field::Idea).trim(), 90);
        let mut sections = Vec::new();
        for section in self
            .brief
            .get(Field::Features)
            .split(['\n', ';'])
            .chain(proposal.increments.iter().map(|i| i.title.as_str()))
            .chain(
                proposal
                    .increments
                    .iter()
                    .flat_map(|i| i.criteria.iter().map(String::as_str)),
            )
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let text = label(section, 52);
            if !sections.contains(&text) {
                sections.push(text);
            }
            if sections.len() == 5 {
                break;
            }
        }
        let journey = self.brief.get(Field::Journey).trim();
        let action = if journey.is_empty() {
            &proposal.increments[0].title
        } else {
            journey
        };
        [
            (Layout::Sidebar, Palette::Ocean),
            (Layout::Board, Palette::Forest),
            (Layout::Focus, Palette::Plum),
        ]
        .into_iter()
        .map(|(layout, palette)| Concept {
            layout,
            palette,
            title: title.clone(),
            sections: sections.clone(),
            action: label(action, 56),
            annotation: String::new(),
            rejection: String::new(),
        })
        .collect()
    }

    pub(super) fn design_action(&mut self, action: Action) -> Result<(), Error> {
        if !self.brief.visual || !matches!(self.status, Status::Proposed | Status::Approved) {
            return Err(Error::Denied);
        }
        let proposal = self.proposal.as_ref().ok_or(Error::Invalid)?;
        let mut design = if let Action::Explore { style, image } = action {
            if !style.is_empty() && !valid_input(&style) {
                return Err(Error::Invalid);
            }
            Design {
                revision: self.sequence,
                style: if style.is_empty() {
                    self.brief.get(Field::Style).into()
                } else {
                    style
                },
                image: image.map(preview).transpose()?,
                concepts: self.concepts(proposal),
                accepted: None,
            }
        } else {
            let mut design = self.design.take().ok_or(Error::Denied)?;
            let original = design.accepted;
            match action {
                Action::Annotate(index, text) => {
                    if !text.is_empty() && !valid_input(&text) {
                        return Err(Error::Invalid);
                    }
                    let concept = design.concepts.get_mut(index).ok_or(Error::Stale)?;
                    if original == Some(index) && concept.annotation != text {
                        design.accepted = None;
                    }
                    concept.annotation = text;
                }
                Action::RejectConcept(index, reason) => {
                    if !valid_input(&reason) {
                        return Err(Error::Invalid);
                    }
                    design
                        .concepts
                        .get_mut(index)
                        .ok_or(Error::Stale)?
                        .rejection = reason;
                    if original == Some(index) {
                        design.accepted = None;
                    }
                }
                Action::Vary(index) => {
                    let mut variant = design.concepts.get(index).ok_or(Error::Stale)?.clone();
                    variant.rejection.clear();
                    variant.layout = match variant.layout {
                        Layout::Sidebar => Layout::Focus,
                        Layout::Focus => Layout::Board,
                        Layout::Board => Layout::Sidebar,
                    };
                    variant.palette = match variant.palette {
                        Palette::Forest => Palette::Plum,
                        Palette::Plum => Palette::Ocean,
                        Palette::Ocean => Palette::Forest,
                    };
                    if !variant.sections.is_empty() {
                        variant.sections.rotate_left(1);
                    }
                    design.concepts.push(variant);
                }
                Action::Choose(index) => {
                    if !design
                        .concepts
                        .get(index)
                        .ok_or(Error::Stale)?
                        .rejection
                        .is_empty()
                    {
                        return Err(Error::Denied);
                    }
                    design.accepted = Some(index);
                }
                _ => return Err(Error::Denied),
            }
            if original.is_some() && design.accepted == original {
                // Exploring alternatives changes the decision history, not
                // the approved visual contract used by completed increments.
                self.design = Some(design);
                return Ok(());
            }
            design
        };
        design.revision = self.sequence;
        // A revised visual decision changes the implementation contract only
        // for the designated visual increments and their consumers.
        self.invalidate(proposal.affected(|i| i.fields.contains(&Field::Style)));
        self.design = Some(design);
        self.status = Status::Proposed;
        Ok(())
    }

    /// Compact text for the original worker and independent review. Image
    /// contents remain private in the journal and are never sent to T3.
    pub fn reference(&self) -> Option<String> {
        let design = self.design.as_ref()?;
        let index = design.accepted?;
        let concept = design.concepts.get(index)?;
        if !concept.rejection.is_empty() {
            return None;
        }
        let sections = concept.sections.join(" / ");
        Some(format!(
            "Visual QA r{} #{}: verify {:?}, bg/text/accent {}, title {}, sections [{}], action {}, style {}, notes {}",
            design.revision,
            index + 1,
            concept.layout,
            concept.palette.colors().join("/"),
            concept.title,
            sections,
            concept.action,
            design.style,
            concept.annotation
        ))
    }
}
