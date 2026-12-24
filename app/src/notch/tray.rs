use super::draw;
use super::Pages;
use crate::{icons, theme};
use egui::{pos2, vec2, Align2, Rect, Sense, Shape, Stroke, Ui};
use std::path::{Path, PathBuf};

pub const SIZE: egui::Vec2 = vec2(580.0, 172.0);
const CELL: egui::Vec2 = vec2(92.0, 108.0);

fn name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned())
}

pub fn add(files: &mut Vec<PathBuf>, dropped: Vec<PathBuf>) -> bool {
    let before = files.len();
    for path in dropped {
        if !files.contains(&path) {
            files.push(path);
        }
    }
    files.len() != before
}

pub fn ui(ui: &mut Ui, rect: Rect, pages: &mut Pages, hovering: bool) {
    let area = rect.shrink(14.0);
    let color = if hovering { draw::BLUE() } else { theme::fg(20) };
    let corners = 16.0;
    let mut outline = Vec::new();
    for (center, from) in [(area.left_top() + vec2(corners, corners), 180.0f32), (area.right_top() + vec2(-corners, corners), 270.0), (area.right_bottom() - vec2(corners, corners), 0.0), (area.left_bottom() + vec2(corners, -corners), 90.0)] {
        outline.extend((0..=8).map(|i| {
            let angle = (from + 90.0 * i as f32 / 8.0).to_radians();
            center + vec2(angle.cos(), angle.sin()) * corners
        }));
    }
    outline.push(outline[0]);
    if hovering {
        ui.painter().rect_filled(area, corners, draw::BLUE().gamma_multiply(0.12));
    }
    ui.painter().extend(Shape::dashed_line(&outline, Stroke::new(1.5, color), 7.0, 6.0));
    if pages.saved.files.is_empty() {
        icons::paint_glyph(ui, "inbox", Rect::from_center_size(area.center() - vec2(0.0, 28.0), vec2(26.0, 26.0)), if hovering { theme::FG() } else { theme::FG_60() });
        draw::empty(ui, area.translate(vec2(0.0, 14.0)), "Drop files here", "Keep them at hand, then drag them out where you need them");
        return;
    }
    let clear = crate::i18n::tr("Clear All");
    let width = draw::text_width(ui, &clear, 11.0, true) + 20.0;
    let (mut removed, mut wipe) = (None, false);
    let list = area.shrink2(vec2(10.0, 8.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list).layout(egui::Layout::left_to_right(egui::Align::Center)));
    egui::ScrollArea::horizontal().id_salt("notch-tray").auto_shrink(false).show(&mut child, |ui| {
        for (i, path) in pages.saved.files.iter().enumerate() {
            let (cell, _) = ui.allocate_exact_size(CELL, Sense::hover());
            let title = name(path);
            let response = ui.interact(cell, egui::Id::unique(("notch-file", path)), Sense::click_and_drag());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
            let hovered = ui.rect_contains_pointer(cell);
            if hovered || response.has_focus() {
                ui.painter().rect_filled(cell, 10.0, theme::fg(7));
            }
            let gone = !path.exists();
            let icon = Rect::from_center_size(pos2(cell.center().x, cell.top() + 38.0), vec2(48.0, 48.0));
            let image = egui::Image::new(format!("appicon://{}t/{}", (48.0 * ui.ctx().pixels_per_point()).round() as u32, path.display()));
            if gone { icons::paint_glyph(ui, "file-text", icon.shrink(10.0), theme::FG_40()) } else { image.paint_at(ui, fit(icon, image.load_and_calc_size(ui, icon.size()))) }
            draw::literal(ui, pos2(cell.center().x, cell.top() + 76.0), Align2::CENTER_CENTER, &title, 11.0, true, if gone { theme::FG_40() } else { theme::FG() }, cell.width() - 8.0);
            if gone {
                draw::label(ui, pos2(cell.center().x, cell.top() + 92.0), Align2::CENTER_CENTER, "File not found", 10.0, false, theme::FG_60(), cell.width());
            }
            let response = response.on_hover_text(path.to_string_lossy());
            if response.double_clicked() && !gone {
                if let Err(e) = crate::apps::launch(&path.to_string_lossy(), false) {
                    eprintln!("openray: {e}");
                }
            }
            if response.drag_started() && !gone {
                pages.drag_out = Some(path.clone());
            }
            if hovered && draw::round(ui, cell.right_top() + vec2(-12.0, 12.0), 18.0, "x", "Remove from Tray", (theme::PANEL(), theme::FG())) {
                removed = Some(i);
            }
        }
    });
    let button = Rect::from_min_size(pos2(area.right() - width - 8.0, area.bottom() - 28.0), vec2(width, 20.0));
    if draw::pill(ui, button, &clear, 11.0, (theme::PANEL(), theme::FG_60())) {
        wipe = true;
    }
    if let Some(i) = removed {
        pages.saved.files.remove(i);
        pages.save();
    }
    if wipe {
        pages.saved.files.clear();
        pages.save();
    }
}

fn fit(rect: Rect, size: Option<egui::Vec2>) -> Rect {
    Rect::from_center_size(rect.center(), size.unwrap_or(rect.size()).min(rect.size()))
}

pub fn drag_out(path: &Path) -> windows::core::Result<()> {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::IDataObject;
    use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK};
    use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName, SHDoDragDrop};
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
        SHDoDragDrop(None, &data, None, DROPEFFECT_COPY | DROPEFFECT_LINK)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_kept_once() {
        let mut files = vec![PathBuf::from("C:\\a.txt")];
        assert!(!add(&mut files, vec!["C:\\a.txt".into()]));
        assert!(add(&mut files, vec!["C:\\b.txt".into(), "C:\\a.txt".into()]));
        assert_eq!((files.len(), name(&files[1])), (2, "b.txt".to_owned()));
    }
}
