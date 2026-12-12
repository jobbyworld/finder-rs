//! The closed scales of the look: the sizes of text and the steps of spacing. A size drawn by hand (a painter
//! text, a `RichText::size`) is one of [`text`]; a margin or a gap is a step of 4. The radii are those of the style
//! sheet (`radius.s|m|l`), the widgets read them from its tokens.

/// The seven sizes of text, in points, from the smallest that is still read (11) to the title of a page
pub mod text {
    /// a hint, a count, a badge
    pub const XS: f32 = 11.0;
    /// a secondary label, the small text style
    pub const S: f32 = 12.0;
    /// a dense label: a column header, a code block
    pub const M: f32 = 13.0;
    /// the body
    pub const BODY: f32 = 14.0;
    /// the title of a dialog or of a section
    pub const L: f32 = 16.0;
    /// a heading
    pub const XL: f32 = 20.0;
    /// the title of a page
    pub const XXL: f32 = 28.0;
    /// all of them, smallest first
    pub const ALL: [f32; 7] = [XS, S, M, BODY, L, XL, XXL];
}

/// The step of the grid of spacing: a margin, a gap or a padding is a multiple of it
pub const GRID: f32 = 4.0;

/// `n` steps of the grid
pub const fn space(n: u8) -> f32 {
    n as f32 * GRID
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_text_scale_is_closed_and_rises() {
        assert_eq!(super::text::ALL.len(), 7);
        assert!(super::text::ALL.windows(2).all(|w| w[0] < w[1]));
        assert!(super::text::ALL[0] >= 11.0);
        assert_eq!(super::space(3), 12.0);
    }
}
