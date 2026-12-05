//! Vector plan drawing into a PDF content stream.

use pdf_writer::{Content, Name, Str};

use crate::layout::{PageLayout, world_to_page, TITLE_BLOCK_PT, MARGIN_PT};
use crate::snapshot::{
    PaperSize, PrintFootprint, PrintOpening, PrintOptions, PrintPlanWall, PrintRoom, PrintSnapshot,
    PrintWallSide,
};

const DIM_OFFSET_M: f32 = 0.35;

pub(crate) fn draw_vector_plan(
    content: &mut Content,
    snapshot: &PrintSnapshot,
    options: &PrintOptions,
    layout: &PageLayout,
    font: Name,
) {
    // Light floor fills
    content.set_fill_rgb(0.96, 0.97, 0.98);
    for room in &snapshot.rooms {
        fill_room(content, layout, room);
    }

    content.set_stroke_rgb(0.12, 0.18, 0.28);
    content.set_line_width(1.25);
    for room in &snapshot.rooms {
        stroke_room_walls(content, layout, room);
    }

    content.set_line_width(1.0);
    for wall in &snapshot.plan_walls {
        stroke_plan_wall(content, layout, wall);
    }

    if options.include_furniture {
        content.set_stroke_rgb(0.25, 0.40, 0.55);
        content.set_fill_rgb(0.75, 0.85, 0.95);
        content.set_line_width(0.7);
        for foot in &snapshot.furniture {
            fill_stroke_footprint(content, layout, *foot);
        }
    }

    // Dimensions + names
    content.set_fill_rgb(0.10, 0.12, 0.18);
    content.set_stroke_rgb(0.35, 0.40, 0.48);
    content.set_line_width(0.5);
    for room in &snapshot.rooms {
        draw_room_dims(content, layout, room, font);
        draw_room_name(content, layout, room, font);
    }

    draw_scale_bar(content, layout, font);
    draw_title_block(content, snapshot, options, layout, font, None);
}

pub(crate) fn draw_title_block(
    content: &mut Content,
    snapshot: &PrintSnapshot,
    options: &PrintOptions,
    layout: &PageLayout,
    font: Name,
    scale_override: Option<u32>,
) {
    let y0 = MARGIN_PT;
    let y1 = MARGIN_PT + TITLE_BLOCK_PT - 4.0;
    content.set_stroke_rgb(0.2, 0.2, 0.25);
    content.set_line_width(0.6);
    content.move_to(MARGIN_PT, y1);
    content.line_to(layout.page_w - MARGIN_PT, y1);
    content.stroke();

    let scale_n = scale_override.unwrap_or(layout.scale_ratio_n);
    let furniture = if options.include_furniture {
        "yes"
    } else {
        "no"
    };
    let line = format!(
        "{}  |  {}  |  {} landscape  |  1:{}  |  furniture: {}  |  {}",
        ascii_safe(&snapshot.project_name),
        ascii_safe(&snapshot.date_label),
        options.paper.label(),
        scale_n,
        furniture,
        options.mode.label(),
    );

    content.begin_text();
    content.set_font(font, 9.0);
    content.next_line(MARGIN_PT, y0 + 12.0);
    content.show(Str(&pdf_bytes(&line)));
    content.end_text();
}

fn fill_room(content: &mut Content, layout: &PageLayout, room: &PrintRoom) {
    let hw = room.width * 0.5;
    let hd = room.depth * 0.5;
    let (x0, y0) = world_to_page(layout, room.origin_x - hw, room.origin_z - hd);
    let (x1, y1) = world_to_page(layout, room.origin_x + hw, room.origin_z + hd);
    rect_path(content, x0, y0, x1, y1);
    content.fill_nonzero();
}

fn stroke_room_walls(content: &mut Content, layout: &PageLayout, room: &PrintRoom) {
    let hw = room.width * 0.5;
    let hd = room.depth * 0.5;
    let ox = room.origin_x;
    let oz = room.origin_z;
    // Outer corners SW, SE, NE, NW in XZ
    let sw = (ox - hw, oz - hd);
    let se = (ox + hw, oz - hd);
    let ne = (ox + hw, oz + hd);
    let nw = (ox - hw, oz + hd);

    stroke_wall_with_gaps(
        content,
        layout,
        sw,
        se,
        room.width,
        openings_on(room, PrintWallSide::South),
    );
    stroke_wall_with_gaps(
        content,
        layout,
        se,
        ne,
        room.depth,
        openings_on(room, PrintWallSide::East),
    );
    stroke_wall_with_gaps(
        content,
        layout,
        ne,
        nw,
        room.width,
        openings_on(room, PrintWallSide::North),
    );
    stroke_wall_with_gaps(
        content,
        layout,
        nw,
        sw,
        room.depth,
        openings_on(room, PrintWallSide::West),
    );
}

fn openings_on(room: &PrintRoom, wall: PrintWallSide) -> Vec<(f32, f32)> {
    room.openings
        .iter()
        .filter(|o| o.wall == wall)
        .map(|o| (o.offset, o.width))
        .collect()
}

/// Draw a wall edge as solid segments, leaving gaps for openings.
fn stroke_wall_with_gaps(
    content: &mut Content,
    layout: &PageLayout,
    start: (f32, f32),
    end: (f32, f32),
    length: f32,
    mut openings: Vec<(f32, f32)>,
) {
    if length <= 1e-4 {
        return;
    }
    openings.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let dx = end.0 - start.0;
    let dz = end.1 - start.1;
    let mut cursor = 0.0_f32;
    for (along, width) in openings {
        let gap_start = along.clamp(0.0, length);
        let gap_end = (along + width).clamp(0.0, length);
        if gap_start > cursor + 1e-4 {
            let t0 = cursor / length;
            let t1 = gap_start / length;
            line_world(
                content,
                layout,
                start.0 + dx * t0,
                start.1 + dz * t0,
                start.0 + dx * t1,
                start.1 + dz * t1,
            );
        }
        cursor = cursor.max(gap_end);
    }
    if cursor < length - 1e-4 {
        let t0 = cursor / length;
        line_world(
            content,
            layout,
            start.0 + dx * t0,
            start.1 + dz * t0,
            end.0,
            end.1,
        );
    }
}

fn stroke_plan_wall(content: &mut Content, layout: &PageLayout, wall: &PrintPlanWall) {
    let dir = wall.end - wall.start;
    let len = dir.length().max(1e-4);
    let n = glam::Vec2::new(-dir.y, dir.x).normalize() * (wall.thickness.max(0.05) * 0.5);
    // Outer parallel edges with opening gaps along centerline.
    let a0 = wall.start + n;
    let a1 = wall.end + n;
    let b0 = wall.start - n;
    let b1 = wall.end - n;
    stroke_wall_with_gaps(
        content,
        layout,
        (a0.x, a0.y),
        (a1.x, a1.y),
        len,
        wall.openings.clone(),
    );
    stroke_wall_with_gaps(
        content,
        layout,
        (b0.x, b0.y),
        (b1.x, b1.y),
        len,
        wall.openings.clone(),
    );
    // Caps
    line_world(content, layout, a0.x, a0.y, b0.x, b0.y);
    line_world(content, layout, a1.x, a1.y, b1.x, b1.y);
}

fn fill_stroke_footprint(content: &mut Content, layout: &PageLayout, foot: PrintFootprint) {
    let (x0, y0) = world_to_page(layout, foot.min.x, foot.min.y);
    let (x1, y1) = world_to_page(layout, foot.max.x, foot.max.y);
    rect_path(content, x0, y0, x1, y1);
    content.fill_nonzero_and_stroke();
}

fn draw_room_dims(content: &mut Content, layout: &PageLayout, room: &PrintRoom, font: Name) {
    let hw = room.width * 0.5;
    let hd = room.depth * 0.5;
    let ox = room.origin_x;
    let oz = room.origin_z;

    // Width (south)
    let z = oz - hd - DIM_OFFSET_M;
    line_world(content, layout, ox - hw, z, ox + hw, z);
    let label = format_cm(room.width);
    let (tx, ty) = world_to_page(layout, ox, z);
    show_text_at(content, font, 7.0, tx - 12.0, ty - 10.0, &label);

    // Depth (west)
    let x = ox - hw - DIM_OFFSET_M;
    line_world(content, layout, x, oz - hd, x, oz + hd);
    let label = format_cm(room.depth);
    let (tx, ty) = world_to_page(layout, x, oz);
    show_text_at(content, font, 7.0, tx - 28.0, ty - 3.0, &label);
}

fn draw_room_name(content: &mut Content, layout: &PageLayout, room: &PrintRoom, font: Name) {
    let (tx, ty) = world_to_page(layout, room.origin_x, room.origin_z);
    let name = ascii_safe(&room.name);
    let approx_w = name.len() as f32 * 4.0;
    show_text_at(content, font, 10.0, tx - approx_w * 0.5, ty - 3.0, &name);
}

fn draw_scale_bar(content: &mut Content, layout: &PageLayout, font: Name) {
    // Prefer 1 m / 2 m / 5 m bar that fits in ~40 mm on paper.
    let candidates = [1.0_f32, 2.0, 5.0, 10.0];
    let mut bar_m = 1.0;
    for c in candidates {
        if c * layout.pt_per_m < 120.0 {
            bar_m = c;
        }
    }
    let bar_pt = bar_m * layout.pt_per_m;
    let x0 = layout.content_min_x;
    let y0 = layout.content_min_y + 6.0;
    content.set_stroke_rgb(0.1, 0.1, 0.1);
    content.set_fill_rgb(0.1, 0.1, 0.1);
    content.set_line_width(1.2);
    content.move_to(x0, y0);
    content.line_to(x0 + bar_pt, y0);
    content.stroke();
    content.move_to(x0, y0 - 3.0);
    content.line_to(x0, y0 + 3.0);
    content.stroke();
    content.move_to(x0 + bar_pt, y0 - 3.0);
    content.line_to(x0 + bar_pt, y0 + 3.0);
    content.stroke();
    show_text_at(
        content,
        font,
        7.0,
        x0,
        y0 + 6.0,
        &format!("{} m  (1:{})", trim_float(bar_m), layout.scale_ratio_n),
    );
}

fn line_world(
    content: &mut Content,
    layout: &PageLayout,
    x0: f32,
    z0: f32,
    x1: f32,
    z1: f32,
) {
    let (ax, ay) = world_to_page(layout, x0, z0);
    let (bx, by) = world_to_page(layout, x1, z1);
    content.move_to(ax, ay);
    content.line_to(bx, by);
    content.stroke();
}

fn rect_path(content: &mut Content, x0: f32, y0: f32, x1: f32, y1: f32) {
    let min_x = x0.min(x1);
    let max_x = x0.max(x1);
    let min_y = y0.min(y1);
    let max_y = y0.max(y1);
    content.move_to(min_x, min_y);
    content.line_to(max_x, min_y);
    content.line_to(max_x, max_y);
    content.line_to(min_x, max_y);
    content.close_path();
}

fn show_text_at(content: &mut Content, font: Name, size: f32, x: f32, y: f32, text: &str) {
    content.begin_text();
    content.set_font(font, size);
    content.next_line(x, y);
    content.show(Str(&pdf_bytes(text)));
    content.end_text();
}

fn format_cm(meters: f32) -> String {
    format!("{:.0} cm", meters * 100.0)
}

fn trim_float(v: f32) -> String {
    if (v - v.round()).abs() < 1e-3 {
        format!("{}", v.round() as i32)
    } else {
        format!("{v:.1}")
    }
}

pub(crate) fn ascii_safe(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii() && !c.is_control() {
                c
            } else {
                '?'
            }
        })
        .collect()
}

fn pdf_bytes(s: &str) -> Vec<u8> {
    ascii_safe(s).into_bytes()
}

#[allow(dead_code)]
pub(crate) fn paper_label(paper: PaperSize) -> &'static str {
    paper.label()
}

#[allow(dead_code)]
pub(crate) fn opening_end(o: &PrintOpening) -> f32 {
    o.offset + o.width
}
