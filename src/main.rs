#![windows_subsystem = "windows"]

use std::collections::HashMap;
use std::thread::sleep;
use std::time::Duration;

use chrono::DateTime;
use eframe::egui;
use everything_direct::{
    bindings::IpcItemFlags, EverythingClient, FileInfo, QueryInfo, RequestFlags,
};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{FILETIME, HWND};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::{
    SHFileOperationW, SHGetFileInfoW, FOF_ALLOWUNDO, FO_DELETE, SHFILEINFOW, SHFILEOPSTRUCTW,
    SHGFI_FLAGS,
};
use windows::Win32::UI::WindowsAndMessaging::*;

mod i18n;
use crate::i18n::Lang;

fn delete_path(path: &str, permanent: bool) {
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
    if result != 0 {
        eprintln!("SHFileOperationW failed: {}", result);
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
    format!("{:.2} {}", size, UNITS[unit])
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
}

struct EverythingBrowser {
    client: Option<EverythingClient>,
    folder_size_indexed: bool,
    lang: Lang,
    drives: Vec<String>,
    roots: Vec<FileNode>,
    selected_drive: Option<String>,
    selected_path: Option<String>,
    pending_delete: Option<String>,
    permanent_delete: bool,
    sort_column: SortColumn,
    sort_ascending: bool,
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
        self.pending_delete = None;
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
            .max_results(500);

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
            .max_results(500);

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
        ui: &mut egui::Ui,
        node: &mut FileNode,
        selected_path: &mut Option<String>,
        pending_delete: &mut Option<String>,
        sort_column: SortColumn,
        sort_ascending: bool,
        client: Option<&EverythingClient>,
        lang: Lang,
        icon_cache: &mut HashMap<String, Option<egui::TextureHandle>>,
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

        ui.horizontal(|ui| {
            ui.set_min_height(20.0);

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
                ui.add(egui::Label::new(egui::RichText::new("  ").size(14.0)));
            }

            if !is_folder {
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
            let delete_req = std::cell::Cell::new(false);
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
                if ui.button(lang.tr("ctx_delete")).clicked() {
                    ui.close_menu();
                    delete_req.set(true);
                }
            });
            if delete_req.get() {
                *pending_delete = Some(full_path.clone());
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.colored_label(egui::Color32::GRAY, &date_str);
                ui.colored_label(egui::Color32::GRAY, &size_str);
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
            ui.indent(egui::Id::new(&node.name).with(&node.path), |ui| {
                for child in &mut node.children {
                    Self::render_node(
                        ui,
                        child,
                        selected_path,
                        pending_delete,
                        sort_column,
                        sort_ascending,
                        client,
                        lang,
                        icon_cache,
                    );
                }
            });
        }
    }
}

impl eframe::App for EverythingBrowser {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            let clicked = ui
                .horizontal_wrapped(|ui| {
                    ui.label(self.lang.tr("toolbar_label"));
                    let mut clicked: Option<String> = None;
                    for drive in &self.drives {
                        let selected = self.selected_drive.as_deref() == Some(drive);
                        if ui.selectable_label(selected, drive).clicked() {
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

                let mut clicked: Option<SortColumn> = None;
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(egui::RichText::new("  ").size(14.0)));
                    let arrow = |col: SortColumn| -> &'static str {
                        if col == sort_col {
                            if sort_asc {
                                " ▲"
                            } else {
                                " ▼"
                            }
                        } else {
                            ""
                        }
                    };
                    if ui
                        .selectable_label(
                            false,
                            format!("{}{}", self.lang.tr("col_name"), arrow(SortColumn::Name)),
                        )
                        .clicked()
                    {
                        clicked = Some(SortColumn::Name);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .selectable_label(
                                false,
                                format!(
                                    "{}{}",
                                    self.lang.tr("col_date"),
                                    arrow(SortColumn::DateModified)
                                ),
                            )
                            .clicked()
                        {
                            clicked = Some(SortColumn::DateModified);
                        }
                        if ui
                            .selectable_label(
                                false,
                                format!("{}{}", self.lang.tr("col_size"), arrow(SortColumn::Size)),
                            )
                            .clicked()
                        {
                            clicked = Some(SortColumn::Size);
                        }
                    });
                });
                if let Some(col) = clicked {
                    self.toggle_sort(col);
                }
                ui.separator();
            }

            egui::ScrollArea::both().show(ui, |ui| {
                if self.roots.is_empty() {
                    ui.label(self.lang.tr("prompt_select_disk"));
                } else {
                    for root in &mut self.roots {
                        Self::render_node(
                            ui,
                            root,
                            &mut self.selected_path,
                            &mut self.pending_delete,
                            self.sort_column,
                            self.sort_ascending,
                            self.client.as_ref(),
                            self.lang,
                            &mut self.icon_cache,
                        );
                    }
                }
            });
        });

        if let Some(ref path) = self.pending_delete.clone() {
            egui::Window::new(self.lang.tr("dlg_delete_title"))
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new(path).strong());
                    ui.checkbox(&mut self.permanent_delete, self.lang.tr("dlg_delete_permanent"));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(self.lang.tr("btn_delete")).clicked() {
                            delete_path(path, self.permanent_delete);
                            Self::remove_node(&mut self.roots, path);
                            self.pending_delete = None;
                            self.selected_path = None;
                            self.permanent_delete = false;
                        }
                        if ui.button(self.lang.tr("btn_cancel")).clicked() {
                            self.pending_delete = None;
                            self.permanent_delete = false;
                        }
                    });
                });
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
        if std::path::Path::new(&path).exists() {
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
            Ok(Box::new(EverythingBrowser {
                client,
                folder_size_indexed,
                lang,
                drives,
                roots: Vec::new(),
                selected_drive: None,
                selected_path: None,
                pending_delete: None,
                permanent_delete: false,
                sort_column: SortColumn::Size,
                sort_ascending: false,
                icon_cache: HashMap::new(),
            }))
        }),
    )
}
