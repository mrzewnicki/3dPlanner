//! Assemble PDF bytes with pdf-writer (pure Rust, WASM-safe).

use image::GenericImageView;
use miniz_oxide::deflate::{CompressionLevel, compress_to_vec_zlib};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, TextStr};

use crate::layout::{PageLayout, layout_aabb};
use crate::snapshot::{PrintOptions, PrintSnapshot};
use crate::vector::{draw_title_block, draw_vector_plan};
use crate::PrintError;

/// Build a vector floor-plan PDF from domain snapshot data.
pub fn build_vector_pdf(
    snapshot: &PrintSnapshot,
    options: &PrintOptions,
) -> Result<Vec<u8>, PrintError> {
    let mut snap = snapshot.clone();
    if !options.include_furniture {
        snap.furniture.clear();
    }
    if !snap.has_layout() {
        return Err(PrintError::EmptyLayout);
    }
    let bounds = layout_aabb(&snap)?;
    let layout = PageLayout::fit(bounds, options.paper)?;

    let catalog_id = Ref::new(1);
    let page_tree_id = Ref::new(2);
    let page_id = Ref::new(3);
    let font_id = Ref::new(4);
    let content_id = Ref::new(5);
    let info_id = Ref::new(6);
    let font_name = Name(b"F1");

    let mut pdf = Pdf::new();
    pdf.catalog(catalog_id).pages(page_tree_id);
    pdf.pages(page_tree_id).kids([page_id]).count(1);

    let mut page = pdf.page(page_id);
    page.media_box(Rect::new(0.0, 0.0, layout.page_w, layout.page_h));
    page.parent(page_tree_id);
    page.contents(content_id);
    page.resources().fonts().pair(font_name, font_id);
    page.finish();

    pdf.type1_font(font_id).base_font(Name(b"Helvetica"));
    pdf.document_info(info_id)
        .title(TextStr(&snap.project_name))
        .creator(TextStr("Space Designer"));

    let mut content = Content::new();
    draw_vector_plan(&mut content, &snap, options, &layout, font_name);
    pdf.stream(content_id, &content.finish());

    Ok(pdf.finish())
}

/// Embed a PNG (or JPEG) capture into a landscape PDF with a title block.
pub fn build_capture_pdf(
    image_bytes: &[u8],
    snapshot: &PrintSnapshot,
    options: &PrintOptions,
    scale_ratio_n: Option<u32>,
) -> Result<Vec<u8>, PrintError> {
    let dynamic = image::load_from_memory(image_bytes).map_err(|_| PrintError::BadImage)?;
    let (img_w, img_h) = dynamic.dimensions();
    if img_w == 0 || img_h == 0 {
        return Err(PrintError::BadImage);
    }

    let (page_w, page_h) = options.paper.page_size_pt();
    let layout = PageLayout {
        page_w,
        page_h,
        content_min_x: crate::layout::MARGIN_PT,
        content_max_x: page_w - crate::layout::MARGIN_PT,
        content_min_y: crate::layout::MARGIN_PT + crate::layout::TITLE_BLOCK_PT,
        content_max_y: page_h - crate::layout::MARGIN_PT,
        pt_per_m: 1.0,
        world_min: glam::Vec2::ZERO,
        world_max: glam::Vec2::ONE,
        scale_ratio_n: scale_ratio_n.unwrap_or(100),
    };

    let catalog_id = Ref::new(1);
    let page_tree_id = Ref::new(2);
    let page_id = Ref::new(3);
    let font_id = Ref::new(4);
    let content_id = Ref::new(5);
    let image_id = Ref::new(6);
    let info_id = Ref::new(7);
    let font_name = Name(b"F1");
    let image_name = Name(b"Im1");

    let level = CompressionLevel::DefaultLevel as u8;
    let rgb = dynamic.to_rgb8();
    let encoded = compress_to_vec_zlib(rgb.as_raw(), level);

    let mut pdf = Pdf::new();
    pdf.catalog(catalog_id).pages(page_tree_id);
    pdf.pages(page_tree_id).kids([page_id]).count(1);

    {
        let mut page = pdf.page(page_id);
        page.media_box(Rect::new(0.0, 0.0, page_w, page_h));
        page.parent(page_tree_id);
        page.contents(content_id);
        let mut resources = page.resources();
        resources.fonts().pair(font_name, font_id);
        resources.x_objects().pair(image_name, image_id);
        resources.finish();
        page.finish();
    }

    pdf.type1_font(font_id).base_font(Name(b"Helvetica"));
    pdf.document_info(info_id)
        .title(TextStr(&snapshot.project_name))
        .creator(TextStr("Space Designer"));

    {
        let mut image = pdf.image_xobject(image_id, &encoded);
        image.filter(Filter::FlateDecode);
        image.width(img_w as i32);
        image.height(img_h as i32);
        image.color_space().device_rgb();
        image.bits_per_component(8);
        image.finish();
    }

    // Fit image into content area preserving aspect ratio.
    let avail_w = layout.content_max_x - layout.content_min_x;
    let avail_h = layout.content_max_y - layout.content_min_y;
    let img_aspect = img_w as f32 / img_h as f32;
    let box_aspect = avail_w / avail_h;
    let (draw_w, draw_h) = if img_aspect > box_aspect {
        (avail_w, avail_w / img_aspect)
    } else {
        (avail_h * img_aspect, avail_h)
    };
    let x = layout.content_min_x + (avail_w - draw_w) * 0.5;
    let y = layout.content_min_y + (avail_h - draw_h) * 0.5;

    let mut content = Content::new();
    content.save_state();
    content.transform([draw_w, 0.0, 0.0, draw_h, x, y]);
    content.x_object(image_name);
    content.restore_state();
    draw_title_block(
        &mut content,
        snapshot,
        options,
        &layout,
        font_name,
        scale_ratio_n,
    );
    pdf.stream(content_id, &content.finish());

    Ok(pdf.finish())
}
