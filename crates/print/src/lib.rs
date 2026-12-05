//! PDF print export for floor plans (no Bevy, WASM-safe).
//!
//! Vector mode draws rooms / openings / dimensions from a thin snapshot DTO.
//! Blueprint capture mode embeds a PNG viewport crop into an A3/A4 landscape page.

mod layout;
mod pdf;
mod snapshot;
mod vector;

pub use layout::{PageLayout, layout_aabb, world_to_page};
pub use pdf::{build_capture_pdf, build_vector_pdf};
pub use snapshot::{
    PaperSize, PrintFootprint, PrintMode, PrintOpening, PrintOptions, PrintPlanWall, PrintRoom,
    PrintSnapshot, PrintWallSide,
};

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PrintError {
    #[error("layout has no geometry to print")]
    EmptyLayout,
    #[error("invalid paper size")]
    InvalidPaper,
    #[error("failed to decode capture image")]
    BadImage,
    #[error("PDF assembly failed")]
    Assemble,
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;

    fn sample_snapshot(with_furniture: bool) -> PrintSnapshot {
        let furniture = if with_furniture {
            vec![PrintFootprint {
                min: Vec2::new(0.5, 0.5),
                max: Vec2::new(1.5, 1.2),
            }]
        } else {
            Vec::new()
        };
        PrintSnapshot {
            project_name: "Test Project".into(),
            date_label: "2026-12-05".into(),
            rooms: vec![PrintRoom {
                name: "Living".into(),
                origin_x: 0.0,
                origin_z: 0.0,
                width: 5.0,
                depth: 4.0,
                wall_thickness: 0.15,
                openings: vec![PrintOpening {
                    wall: PrintWallSide::South,
                    offset: 2.0,
                    width: 0.9,
                }],
            }],
            plan_walls: Vec::new(),
            furniture,
        }
    }

    #[test]
    fn paper_page_boxes_landscape() {
        let a4 = PaperSize::A4.page_size_pt();
        assert!((a4.0 - 841.89).abs() < 0.01);
        assert!((a4.1 - 595.28).abs() < 0.01);
        let a3 = PaperSize::A3.page_size_pt();
        assert!((a3.0 - 1190.55).abs() < 0.01);
        assert!((a3.1 - 841.89).abs() < 0.01);
    }

    #[test]
    fn aabb_maps_into_page_margins() {
        let snap = sample_snapshot(false);
        let aabb = layout_aabb(&snap).expect("aabb");
        let opts = PrintOptions {
            paper: PaperSize::A4,
            mode: PrintMode::Vector,
            include_furniture: false,
        };
        let page = PageLayout::fit(aabb, opts.paper).expect("fit");
        let (px0, py0) = world_to_page(&page, aabb.min.x, aabb.min.y);
        let (px1, py1) = world_to_page(&page, aabb.max.x, aabb.max.y);
        assert!(px0 >= page.content_min_x - 0.5);
        assert!(px1 <= page.content_max_x + 0.5);
        assert!(py0.min(py1) >= page.content_min_y - 0.5);
        assert!(py0.max(py1) <= page.content_max_y + 0.5);
        assert!(page.scale_ratio_n >= 1);
    }

    #[test]
    fn vector_pdf_nonempty_a4_and_a3() {
        let snap = sample_snapshot(true);
        for paper in [PaperSize::A4, PaperSize::A3] {
            let bytes = build_vector_pdf(
                &snap,
                &PrintOptions {
                    paper,
                    mode: PrintMode::Vector,
                    include_furniture: true,
                },
            )
            .expect("pdf");
            assert!(bytes.len() > 200);
            assert!(bytes.starts_with(b"%PDF"));
        }
    }

    #[test]
    fn furniture_flag_changes_vector_content() {
        let with = sample_snapshot(true);
        let without = sample_snapshot(false);
        let opts_on = PrintOptions {
            paper: PaperSize::A4,
            mode: PrintMode::Vector,
            include_furniture: true,
        };
        let opts_off = PrintOptions {
            paper: PaperSize::A4,
            mode: PrintMode::Vector,
            include_furniture: false,
        };
        let pdf_on = build_vector_pdf(&with, &opts_on).unwrap();
        let pdf_off = build_vector_pdf(&without, &opts_off).unwrap();
        assert_ne!(pdf_on, pdf_off);
        // Including furniture should produce a larger content stream.
        assert!(pdf_on.len() > pdf_off.len());
    }

    #[test]
    fn capture_pdf_embeds_png() {
        // 2x2 RGB PNG
        let mut img = image::RgbImage::new(2, 2);
        img.put_pixel(0, 0, image::Rgb([10, 20, 30]));
        img.put_pixel(1, 0, image::Rgb([40, 50, 60]));
        img.put_pixel(0, 1, image::Rgb([70, 80, 90]));
        img.put_pixel(1, 1, image::Rgb([100, 110, 120]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(
                &mut std::io::Cursor::new(&mut png),
                image::ImageFormat::Png,
            )
            .unwrap();

        let snap = sample_snapshot(false);
        let bytes = build_capture_pdf(
            &png,
            &snap,
            &PrintOptions {
                paper: PaperSize::A4,
                mode: PrintMode::BlueprintCapture,
                include_furniture: false,
            },
            Some(100),
        )
        .expect("capture pdf");
        assert!(bytes.starts_with(b"%PDF"));
        assert!(bytes.len() > 300);
    }
}
