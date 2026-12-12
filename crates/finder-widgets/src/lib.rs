//! Generic widgets: columns, tables, grids, tabs, docking paint, dates, calendar, kanban, chips.

pub mod a11y;
pub mod button;
pub mod calendar;
pub mod chips;
pub mod clipboard;
pub mod columns;
pub use finder_dates::date_input;
pub mod date_pick;
pub mod date_range;
pub mod dock_draw;
pub mod floating;
pub mod grid;
pub use finder_dates::human_date;
pub mod icons;
pub mod kanban;
pub mod menu_list;
pub mod section;
pub mod segmented;
pub mod tab_paint;
pub mod tab_style;
pub mod table;
pub mod tabs;
pub mod thumbnails;
pub mod view_bar;
pub mod view_input;
