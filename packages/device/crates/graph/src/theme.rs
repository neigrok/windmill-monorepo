// World units: the diameter a step is drawn in.
pub const NODE_SIZE: f64 = 56.0;

// The body disc fills this share of a step's size, and a crowned root's is this many times wider.
pub const BODY_FRACTION: f64 = 0.84;
pub const ROOT_BODY_SCALE: f64 = 1.55;
pub const BODY_WU: f64 = NODE_SIZE * BODY_FRACTION;

// The zoom at which an ordinary body is 52 px across, and the phone's, at which it is 40.
pub const WORKING_ZOOM: f64 = 52.0 / BODY_WU;
pub const PHONE_WORKING_ZOOM: f64 = 40.0 / BODY_WU;

// A body is never drawn narrower than this at any zoom, and a crowned root's never narrower than its own floor.
pub const MIN_BODY_PX: f64 = 6.0;
pub const MIN_ROOT_BODY_PX: f64 = 9.0;

// The selected disc is drawn this much larger, and its caption keeps clear of the grown rim.
pub const SELECTED_SCALE: f64 = 1.14;

// A caption is text of one size at any zoom, beside its disc: at most two lines inside a box of the greatest width.
pub const CAPTION_LINE_PX: f64 = 20.0;
pub const CAPTION_MAX_WIDTH_PX: f64 = 168.0;
pub const CAPTION_PAD_PX: f64 = 4.0;
pub const CAPTION_GAP_PX: f64 = 8.0;
pub const CAPTION_MAX_LINES: f64 = 2.0;
pub const CAPTION_TEXT_PX: f64 = CAPTION_MAX_WIDTH_PX - CAPTION_PAD_PX * 2.0;

// The width the layout reserves for each code point of a label, whatever font draws it.
pub const CAPTION_CHAR_PX: f64 = 6.65;
