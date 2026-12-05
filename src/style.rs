//! Cell styles for XLSX exports.

/// How a cell looks: its font, fill, alignment and number format.
///
/// Styles apply to XLSX files. ODS and CSV files are written without them.
///
/// ```
/// use laravel_fast_excel::{Align, Style};
///
/// let header = Style::new().bold().font_color(0xFFFFFF).background_color(0x1F4E78).align(Align::Center);
/// ```
#[derive(Debug, Clone, PartialEq, Default)]
#[must_use]
#[allow(clippy::struct_excessive_bools)]
pub struct Style {
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) underline: bool,
    pub(crate) strikethrough: bool,
    pub(crate) font_size: Option<f64>,
    pub(crate) font_name: Option<String>,
    pub(crate) font_color: Option<u32>,
    pub(crate) background_color: Option<u32>,
    pub(crate) wrap_text: bool,
    pub(crate) align: Option<Align>,
    pub(crate) number_format: Option<String>,
}

/// Where a cell's content sits across the cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Align {
    /// Against the left edge.
    Left,
    /// In the middle.
    Center,
    /// Against the right edge.
    Right,
    /// Stretched to both edges.
    Justify,
}

impl Style {
    /// A style that changes nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Bold text.
    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    /// Italic text.
    pub fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    /// Underlined text.
    pub fn underline(mut self) -> Self {
        self.underline = true;
        self
    }

    /// Struck-through text.
    pub fn strikethrough(mut self) -> Self {
        self.strikethrough = true;
        self
    }

    /// The font size, in points.
    pub fn font_size(mut self, points: f64) -> Self {
        self.font_size = Some(points);
        self
    }

    /// The font, such as `"Arial"`.
    pub fn font_name(mut self, name: impl Into<String>) -> Self {
        self.font_name = Some(name.into());
        self
    }

    /// The text color, as `0xRRGGBB`.
    pub fn font_color(mut self, rgb: u32) -> Self {
        self.font_color = Some(rgb);
        self
    }

    /// The cell's fill color, as `0xRRGGBB`.
    pub fn background_color(mut self, rgb: u32) -> Self {
        self.background_color = Some(rgb);
        self
    }

    /// Wrap long text onto more lines.
    pub fn wrap_text(mut self) -> Self {
        self.wrap_text = true;
        self
    }

    /// Where the content sits across the cell.
    pub fn align(mut self, align: Align) -> Self {
        self.align = Some(align);
        self
    }

    /// The number format, as Excel writes it, such as `"0.00"` or `"dd/mm/yyyy"`.
    pub fn number_format(mut self, format: impl Into<String>) -> Self {
        self.number_format = Some(format.into());
        self
    }

    /// This style with `other` on top: what `other` sets wins, as a column style wins over the
    /// row style.
    pub(crate) fn merged(&self, other: &Self) -> Self {
        Self {
            bold: self.bold || other.bold,
            italic: self.italic || other.italic,
            underline: self.underline || other.underline,
            strikethrough: self.strikethrough || other.strikethrough,
            font_size: other.font_size.or(self.font_size),
            font_name: other.font_name.clone().or_else(|| self.font_name.clone()),
            font_color: other.font_color.or(self.font_color),
            background_color: other.background_color.or(self.background_color),
            wrap_text: self.wrap_text || other.wrap_text,
            align: other.align.or(self.align),
            number_format: other
                .number_format
                .clone()
                .or_else(|| self.number_format.clone()),
        }
    }
}
