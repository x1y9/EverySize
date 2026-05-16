#![windows_subsystem = "windows"]

use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::sync::mpsc;
use std::thread::sleep;
use std::time::Duration;

use chrono::DateTime;
use eframe::egui;
use egui_extras::{Column, TableBuilder};
use everything_direct::{
    bindings::IpcItemFlags, EverythingClient, FileInfo, QueryInfo, RequestFlags,
};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{FILETIME, HWND};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW};
use windows::Win32::UI::Shell::{
    SHFileOperationW, SHGetFileInfoW, FOF_ALLOWUNDO, FO_DELETE, SHFILEINFOW, SHFILEOPSTRUCTW,
    SHGFI_FLAGS,
};
use windows::Win32::UI::WindowsAndMessaging::*;

mod i18n;
use crate::i18n::Lang;

fn delete_path(path: &str, permanent: bool) -> bool {
    let wide: Vec<u16> = path
        .encode_utf16()
        .chain(std::iter::once(0))
        .chain(std::iter::once(0))
        .collect();
    let mut op = SHFILEOPSTRUCTW {
        hwnd: HWND::default(),
        wFunc: FO_DELETE,
        pFrom: PCWSTR::from_raw(wide.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: if permanent { 0 } else { FOF_ALLOWUNDO.0 as u16 },
        fAnyOperationsAborted: false.into(),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };
    let result = unsafe { SHFileOperationW(&mut op) };
    if result != 0 || op.fAnyOperationsAborted.as_bool() {
        if result != 0 {
            eprintln!("SHFileOperationW failed: {}", result);
        }
        false
    } else {
        true
    }
}

fn wide_to_string(s: &[u16]) -> String {
    let trimmed = s.split(|&c| c == 0).next().unwrap_or(s);
    String::from_utf16_lossy(trimmed)
}

fn fmt_size(bytes: i64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    format!("{:.1} {}", size, UNITS[unit])
}

fn filetime_to_string(ft: FILETIME) -> String {
    let value: u64 = (ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64;
    let unix_seconds = (value / 10_000_000).saturating_sub(11644473600);
    DateTime::from_timestamp(unix_seconds as i64, 0)
        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq)]
enum SortColumn {
    Name,
    Size,
    DateModified,
}

#[derive(Clone)]
struct FileNode {
    name: String,
    path: String,
    size: i64,
    date_modified: Option<FILETIME>,
    is_folder: bool,
    children: Vec<FileNode>,
    expanded: bool,
    loaded: bool,
}

fn filetime_value(ft: &FILETIME) -> u64 {
    (ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64
}

struct DriveInfo {
    total: i64,
    usage: f64,
}

fn get_drive_info(drive: &str) -> DriveInfo {
    let path: Vec<u16> = format!("{}\\", drive).encode_utf16().chain(Some(0)).collect();
    let mut free_bytes = 0u64;
    let mut total_bytes = 0u64;
    unsafe {
        if GetDiskFreeSpaceExW(
            PCWSTR::from_raw(path.as_ptr()),
            Some(&mut free_bytes),
            Some(&mut total_bytes),
            None,
        )
        .is_ok()
        {
            let total = total_bytes as i64;
            let usage = if total_bytes > 0 {
                (total_bytes - free_bytes) as f64 / total_bytes as f64
            } else {
                0.0
            };
            DriveInfo { total, usage }
        } else {
            DriveInfo { total: 0, usage: 0.0 }
        }
    }
}

fn sort_nodes(nodes: &mut [FileNode], col: SortColumn, asc: bool) {
    nodes.sort_by(|a, b| {
        let folder_cmp = b.is_folder.cmp(&a.is_folder);
        if folder_cmp != std::cmp::Ordering::Equal {
            return folder_cmp;
        }
        let cmp = match col {
            SortColumn::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            SortColumn::Size => a.size.cmp(&b.size),
            SortColumn::DateModified => {
                let va = a.date_modified.as_ref().map(filetime_value).unwrap_or(0);
                let vb = b.date_modified.as_ref().map(filetime_value).unwrap_or(0);
                va.cmp(&vb)
            }
        };
        if asc {
            cmp
        } else {
            cmp.reverse()
        }
    });
    for node in nodes.iter_mut() {
        if node.expanded {
            sort_nodes(&mut node.children, col, asc);
        }
    }
}

struct EverythingBrowser {
    client: Option<EverythingClient>,
    folder_size_indexed: bool,
    lang: Lang,
    drives: Vec<String>,
    roots: Vec<FileNode>,
    selected_drive: Option<String>,
    selected_path: Option<String>,
    delete_tx: mpsc::Sender<(String, bool)>,
    delete_rx: mpsc::Receiver<(String, bool)>,
    sort_column: SortColumn,
    sort_ascending: bool,
    drive_total_space: i64,
    icon_cache: HashMap<String, Option<egui::TextureHandle>>,
}

fn get_or_load_icon<'a>(
    cache: &'a mut HashMap<String, Option<egui::TextureHandle>>,
    ctx: &'a egui::Context,
    ext: &str,
) -> Option<&'a egui::TextureHandle> {
    let ext = ext.to_lowercase();
    if !cache.contains_key(&ext) {
        let icon = unsafe { load_shell_icon(ctx, &ext) };
        cache.insert(ext.clone(), icon);
    }
    cache.get(&ext).and_then(|o| o.as_ref())
}

unsafe fn load_shell_icon(ctx: &egui::Context, ext: &str) -> Option<egui::TextureHandle> {
    let test_name = format!("file{}", ext);
    let wide: Vec<u16> = test_name.encode_utf16().chain(Some(0)).collect();
    let mut shfi: SHFILEINFOW = std::mem::zeroed();
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    let result = SHGetFileInfoW(
        PCWSTR::from_raw(wide.as_ptr()),
        FILE_FLAGS_AND_ATTRIBUTES(0),
        Some(&mut shfi as *mut _),
        std::mem::size_of::<SHFILEINFOW>() as u32,
        SHGFI_FLAGS(0x100 | 0x1 | 0x10),
    );
    if result == 0 {
        return None;
    }
    let hicon = shfi.hIcon;

    let mut ii: ICONINFO = std::mem::zeroed();
    if GetIconInfo(hicon, &mut ii).is_ok() {
        let mut bm: BITMAP = std::mem::zeroed();
        let written = GetObjectW(
            HGDIOBJ(ii.hbmColor.0 as *mut _),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut _),
        );
        if written != 0 && bm.bmWidth > 0 && bm.bmHeight > 0 {
            let w = bm.bmWidth;
            let h = bm.bmHeight;
            let hdc = CreateCompatibleDC(Some(HDC::default()));
            if !hdc.is_invalid() {
                let _ = SelectObject(hdc, HGDIOBJ(ii.hbmColor.0 as *mut _));
                let mut bmi: BITMAPINFO = std::mem::zeroed();
                bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                bmi.bmiHeader.biWidth = w;
                bmi.bmiHeader.biHeight = -h;
                bmi.bmiHeader.biPlanes = 1;
                bmi.bmiHeader.biBitCount = 32;
                bmi.bmiHeader.biCompression = 0;
                let mut pixels = vec![0u8; (w * h * 4) as usize];
                let ret = GetDIBits(
                    hdc,
                    ii.hbmColor,
                    0,
                    h as u32,
                    Some(pixels.as_mut_ptr() as *mut _),
                    &mut bmi as *mut _,
                    DIB_USAGE(0),
                );
                let _ = DeleteDC(hdc);
                if ret != 0 {
                    for chunk in pixels.chunks_exact_mut(4) {
                        chunk.swap(0, 2);
                    }
                    let image = egui::ColorImage::from_rgba_unmultiplied([w as _, h as _], &pixels);
                    let tex = ctx.load_texture("shicon", image, Default::default());
                    let _ = DestroyIcon(hicon);
                    let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0 as *mut _));
                    let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0 as *mut _));
                    return Some(tex);
                }
            }
        }
        let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0 as *mut _));
        let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0 as *mut _));
    }
    let _ = DestroyIcon(hicon);
    None
}

impl EverythingBrowser {
    fn load_drive(&mut self, drive: &str) {
        self.selected_drive = Some(drive.to_string());
        self.selected_path = None;
        self.drive_total_space = get_drive_info(drive).total;
        self.roots.clear();

        let client = match self.client.as_ref() {
            Some(c) => c,
            None => return,
        };

        let query = QueryInfo::new(format!("parent:\"{}\"", drive))
            .request_flag(
                RequestFlags::NAME
                    | RequestFlags::PATH
                    | RequestFlags::SIZE
                    | RequestFlags::DATE_MODIFIED,
            )
            .max_results(200000);

        match client.query(&query) {
            Ok(result) => {
                self.roots = result
                    .items
                    .into_iter()
                    .filter_map(|item| {
                        let name = item.name.as_deref()?;
                        let name = wide_to_string(name);
                        if name.is_empty() {
                            return None;
                        }
                        let path = item.path.as_deref().map_or(String::new(), wide_to_string);
                        Some(FileNode {
                            name,
                            path,
                            size: item.size.unwrap_or(0),
                            date_modified: item.date_modified,
                            is_folder: item.flags.contains(IpcItemFlags::IS_FOLDER),
                            children: Vec::new(),
                            expanded: false,
                            loaded: false,
                        })
                    })
                    .collect();
                sort_nodes(&mut self.roots, self.sort_column, self.sort_ascending);
            }
            Err(e) => {
                eprintln!("load_drive failed for '{}': {:?}", drive, e);
            }
        }
    }

    fn load_children(
        node: &mut FileNode,
        sort_column: SortColumn,
        sort_ascending: bool,
        client: Option<&EverythingClient>,
    ) {
        let client = match client {
            Some(c) => c,
            None => {
                node.loaded = true;
                return;
            }
        };
        let full_path = format!("{}\\{}", node.path, node.name);
        let query = QueryInfo::new(format!("parent:\"{}\"", full_path))
            .request_flag(
                RequestFlags::NAME
                    | RequestFlags::PATH
                    | RequestFlags::SIZE
                    | RequestFlags::DATE_MODIFIED,
            )
            .max_results(200000);

        match client.query(&query) {
            Ok(result) => {
                node.children = result
                    .items
                    .into_iter()
                    .filter_map(|item| {
                        let name = item.name.as_deref()?;
                        let name = wide_to_string(name);
                        if name.is_empty() {
                            return None;
                        }
                        let path = item.path.as_deref().map_or(String::new(), wide_to_string);
                        Some(FileNode {
                            name,
                            path,
                            size: item.size.unwrap_or(0),
                            date_modified: item.date_modified,
                            is_folder: item.flags.contains(IpcItemFlags::IS_FOLDER),
                            children: Vec::new(),
                            expanded: false,
                            loaded: false,
                        })
                    })
                    .collect();
                sort_nodes(&mut node.children, sort_column, sort_ascending);
                node.loaded = true;
            }
            Err(e) => {
                eprintln!("load_children failed for '{}': {:?}", full_path, e);
                node.loaded = true;
            }
        }
    }

    fn toggle_sort(&mut self, col: SortColumn) {
        if self.sort_column == col {
            self.sort_ascending = !self.sort_ascending;
        } else {
            self.sort_column = col;
            self.sort_ascending = col != SortColumn::Size;
        }
        sort_nodes(&mut self.roots, self.sort_column, self.sort_ascending);
    }

    fn remove_node(nodes: &mut Vec<FileNode>, target: &str) -> bool {
        if let Some(pos) = nodes
            .iter()
            .position(|n| format!("{}\\{}", n.path, n.name) == target)
        {
            nodes.remove(pos);
            return true;
        }
        for node in nodes.iter_mut() {
            if Self::remove_node(&mut node.children, target) {
                return true;
            }
        }
        false
    }

    fn render_node(
        body: &mut egui_extras::TableBody<'_>,
        node: &mut FileNode,
        depth: usize,
        selected_path: &mut Option<String>,
        delete_tx: &mpsc::Sender<(String, bool)>,
        sort_column: SortColumn,
        sort_ascending: bool,
        client: Option<&EverythingClient>,
        lang: Lang,
        icon_cache: &mut HashMap<String, Option<egui::TextureHandle>>,
        drive_total_space: i64,
    ) {
        let name = node.name.clone();
        let size_str = fmt_size(node.size);
        let date_str = node
            .date_modified
            .map(filetime_to_string)
            .unwrap_or_default();
        let is_folder = node.is_folder;
        let full_path = format!("{}\\{}", node.path, node.name);

        let mut toggle = false;
        let mut clicked = false;
        let progress = if drive_total_space > 0 {
            node.size as f64 / drive_total_space as f64
        } else {
            0.0
        };

        body.row(20.0, |mut row| {
            row.col(|ui| {
                if progress > 0.001 {
                    let bar_rect = ui.available_rect_before_wrap();
                    let filled = egui::Rect::from_min_size(
                        bar_rect.min,
                        egui::vec2(bar_rect.width() * progress as f32, bar_rect.height()),
                    );
                    ui.painter().rect_filled(filled, 0.0, egui::Color32::from_rgba_premultiplied(0, 180, 0, 30));
                }
                ui.add_space(depth as f32 * 16.0);
                if is_folder {
                    let arrow = if node.expanded { "▼" } else { "▶" };
                    let resp = ui.add(
                        egui::Button::new(arrow)
                            .frame(false)
                            .min_size(egui::vec2(18.0, 18.0)),
                    );
                    if resp.clicked() {
                        toggle = true;
                    }
                } else {
                    let ext = std::path::Path::new(&name)
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| format!(".{}", e))
                        .unwrap_or_default();
                    if let Some(tex) = get_or_load_icon(icon_cache, ui.ctx(), &ext) {
                        ui.add(egui::Image::new(tex).max_width(16.0));
                    } else {
                        ui.add(egui::Label::new(egui::RichText::new("  ").size(14.0)));
                    }
                }
                let is_selected = selected_path.as_deref() == Some(&full_path);
                let text = egui::RichText::new(&name);
                let resp = ui.selectable_label(is_selected, text);
                if resp.clicked() {
                    clicked = true;
                }
                if resp.double_clicked() {
                    if is_folder {
                        toggle = true;
                    } else {
                        let _ = std::process::Command::new("cmd")
                            .args(["/c", "start", "", &full_path])
                            .creation_flags(0x08000000)
                            .spawn();
                    }
                }
                let tx = delete_tx.clone();
                resp.context_menu(|ui: &mut egui::Ui| {
                    ui.set_min_width(120.0);
                    if ui.button(lang.tr("ctx_copy_name")).clicked() {
                        ui.ctx().copy_text(name.clone());
                        ui.close_menu();
                    }
                    if ui.button(lang.tr("ctx_copy_path")).clicked() {
                        ui.ctx().copy_text(full_path.clone());
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button(lang.tr("ctx_open_explorer")).clicked() {
                        let _ = std::process::Command::new("explorer")
                            .arg("/select,")
                            .arg(&full_path)
                            .spawn();
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button(lang.tr("ctx_recycle_bin")).clicked() {
                        ui.close_menu();
                        let path = full_path.clone();
                        let tx = tx.clone();
                        std::thread::spawn(move || {
                            let ok = delete_path(&path, false);
                            let _ = tx.send((path, ok));
                        });
                    }
                    if ui.button(lang.tr("ctx_delete_permanent")).clicked() {
                        ui.close_menu();
                        let path = full_path.clone();
                        let tx = tx.clone();
                        std::thread::spawn(move || {
                            let ok = delete_path(&path, true);
                            let _ = tx.send((path, ok));
                        });
                    }
                });
            });

            row.col(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.colored_label(egui::Color32::GRAY, &size_str);
                });
            });

            row.col(|ui| {
                ui.colored_label(egui::Color32::GRAY, &date_str);
            });
        });

        if clicked {
            *selected_path = Some(full_path);
        }

        if toggle {
            node.expanded = !node.expanded;
            if node.expanded {
                node.loaded = false;
                Self::load_children(node, sort_column, sort_ascending, client);
            }
        }

        if node.expanded {
            for child in &mut node.children {
                Self::render_node(
                    body,
                    child,
                    depth + 1,
                    selected_path,
                    delete_tx,
                    sort_column,
                    sort_ascending,
                    client,
                    lang,
                    icon_cache,
                    drive_total_space,
                );
            }
        }
    }
}

impl eframe::App for EverythingBrowser {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            let clicked = ui
                .horizontal_wrapped(|ui| {
                    let mut clicked: Option<String> = None;
                    for drive in &self.drives {
                        let selected = self.selected_drive.as_deref() == Some(drive);
                        let info = get_drive_info(drive);
                        let (rect, response) = ui.allocate_exact_size(egui::vec2(150.0, 36.0), egui::Sense::click());
                        let bg = if selected {
                            ui.style().visuals.selection.bg_fill
                        } else if response.hovered() {
                            ui.style().visuals.widgets.hovered.bg_fill
                        } else {
                            ui.style().visuals.window_fill()
                        };
                        ui.painter().rect_filled(rect, 3.0, bg);
                        let inner = rect.shrink2(egui::vec2(6.0, 4.0));
                        ui.painter().text(
                            egui::pos2(inner.left(), inner.top() + 1.0),
                            egui::Align2::LEFT_TOP,
                            &format!("{}  {}", drive, fmt_size(info.total)),
                            egui::FontId::proportional(12.0),
                            ui.style().visuals.text_color(),
                        );
                        let bar_rect = egui::Rect::from_min_size(
                            egui::pos2(inner.left(), inner.bottom() - 8.0),
                            egui::vec2(inner.width() - 36.0, 8.0),
                        );
                        ui.painter().rect_filled(bar_rect, 3.0, egui::Color32::from_gray(50));
                        if info.usage > 0.01 {
                            let filled = egui::Rect::from_min_size(
                                bar_rect.min,
                                egui::vec2(bar_rect.width() * info.usage as f32, bar_rect.height()),
                            );
                            ui.painter().rect_filled(filled, 3.0, egui::Color32::from_rgb(0, 180, 0));
                        }
                        ui.painter().text(
                            egui::pos2(bar_rect.right() + 4.0, bar_rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            &format!("{:.0}%", info.usage * 100.0),
                            egui::FontId::proportional(10.0),
                            egui::Color32::GRAY,
                        );
                        if response.clicked() {
                            clicked = Some(drive.clone());
                        }
                    }
                    clicked
                })
                .inner;
            if let Some(drive) = clicked {
                self.load_drive(&drive);
            }
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            if self.client.is_none() {
                ui.vertical_centered(|ui| {
                    ui.add_space(80.0);
                    ui.label(
                        egui::RichText::new(self.lang.tr("err_no_everything"))
                            .size(18.0)
                            .color(egui::Color32::RED),
                    );
                    ui.label(self.lang.tr("err_no_everything_hint"));
                });
                return;
            }
            if !self.folder_size_indexed {
                ui.vertical_centered(|ui| {
                    ui.add_space(80.0);
                    ui.label(
                        egui::RichText::new(self.lang.tr("err_no_folder_size"))
                            .size(18.0)
                            .color(egui::Color32::RED),
                    );
                    ui.label(self.lang.tr("err_no_folder_size_hint"));
                });
                return;
            }
            if !self.roots.is_empty() {
                let sort_col = self.sort_column;
                let sort_asc = self.sort_ascending;
                let lang = self.lang;
                let client = self.client.as_ref();

                let arrow = |col: SortColumn| -> &'static str {
                    if col == sort_col {
                        if sort_asc { " ▲" } else { " ▼" }
                    } else {
                        ""
                    }
                };
                let mut clicked: Option<SortColumn> = None;

                TableBuilder::new(ui)
                    .striped(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::remainder())
                    .column(Column::auto())
                    .column(Column::auto())
                    .header(22.0, |mut header| {
                        header.col(|ui| {
                            let text = format!("{}{}", lang.tr("col_name"), arrow(SortColumn::Name));
                            if ui.selectable_label(false, text).clicked() {
                                clicked = Some(SortColumn::Name);
                            }
                        });
                        header.col(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let text = format!("{}{}", lang.tr("col_size"), arrow(SortColumn::Size));
                                if ui.selectable_label(false, text).clicked() {
                                    clicked = Some(SortColumn::Size);
                                }
                            });
                        });
                        header.col(|ui| {
                            let text = format!("{}{}", lang.tr("col_date"), arrow(SortColumn::DateModified));
                            if ui.selectable_label(false, text).clicked() {
                                clicked = Some(SortColumn::DateModified);
                            }
                        });
                    })
                    .body(|mut body| {
                        for root in &mut self.roots {
                            Self::render_node(
                                &mut body,
                                root,
                                0,
                                &mut self.selected_path,
                                &self.delete_tx,
                                sort_col,
                                sort_asc,
                                client,
                                lang,
                                &mut self.icon_cache,
                                self.drive_total_space,
                            );
                        }
                    });

                if let Some(col) = clicked {
                    self.toggle_sort(col);
                }
            } else {
                ui.label(self.lang.tr("prompt_select_disk"));
            }
        });

        while let Ok((path, ok)) = self.delete_rx.try_recv() {
            if ok {
                Self::remove_node(&mut self.roots, &path);
                if self.selected_path.as_deref() == Some(&path) {
                    self.selected_path = None;
                }
            }
        }
    }
}

fn setup_fonts(cc: &eframe::CreationContext) {
    let mut fonts = egui::FontDefinitions::default();

    for path in [
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\deng.ttf",
    ] {
        if let Ok(data) = std::fs::read(path) {
            let name = std::path::Path::new(path)
                .file_stem()
                .unwrap()
                .to_str()
                .unwrap()
                .to_string();
            fonts
                .font_data
                .insert(name.clone(), egui::FontData::from_owned(data).into());
            fonts
                .families
                .get_mut(&egui::FontFamily::Proportional)
                .unwrap()
                .push(name.clone());
            fonts
                .families
                .get_mut(&egui::FontFamily::Monospace)
                .unwrap()
                .push(name);
            break;
        }
    }

    cc.egui_ctx.set_fonts(fonts);
}

fn get_logical_drives() -> Vec<String> {
    let mut drives = Vec::new();
    for c in b'A'..=b'Z' {
        let path = format!("{}:\\", c as char);
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        if unsafe { GetDriveTypeW(PCWSTR::from_raw(wide.as_ptr())) } == 3 {
            drives.push(format!("{}:", c as char));
        }
    }
    drives
}

fn load_icon() -> egui::IconData {
    let bytes = include_bytes!("icon.ico");
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let rgba = img.into_rgba8();
            let (w, h) = rgba.dimensions();
            egui::IconData {
                rgba: rgba.into_raw(),
                width: w,
                height: h,
            }
        }
        Err(e) => {
            eprintln!("Failed to decode icon: {}", e);
            egui::IconData::default()
        }
    }
}

fn main() -> eframe::Result<()> {
    let (client, folder_size_indexed) = match EverythingClient::try_new(None) {
        Ok(c) => {
            sleep(Duration::from_millis(200));
            let indexed = c.is_file_info_indexed(FileInfo::FolderSize);
            if !indexed {
                eprintln!("Everything is not indexing folder sizes.");
            }
            (Some(c), indexed)
        }
        Err(e) => {
            eprintln!("Failed to connect to Everything: {:?}", e);
            (None, false)
        }
    };

    let drives = get_logical_drives();
    let lang = Lang::detect();

    let icon = load_icon();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([900.0, 600.0])
            .with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        "EverySize",
        options,
        Box::new(|cc| {
            setup_fonts(cc);
            let (delete_tx, delete_rx) = mpsc::channel();
            Ok(Box::new(EverythingBrowser {
                client,
                folder_size_indexed,
                lang,
                drives,
                roots: Vec::new(),
                selected_drive: None,
                selected_path: None,
                delete_tx,
                delete_rx,
                sort_column: SortColumn::Size,
                sort_ascending: false,
                drive_total_space: 0,
                icon_cache: HashMap::new(),
            }))
        }),
    )
}
