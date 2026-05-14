use windows::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Clone, Copy, PartialEq)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    pub fn detect() -> Self {
        let id = unsafe { GetUserDefaultUILanguage() };
        if id & 0x3FF == 0x04 {
            Lang::Zh
        } else {
            Lang::En
        }
    }

    pub fn tr(self, key: &str) -> &str {
        match self {
            Lang::Zh => match key {
                "toolbar_label" => "磁盘：",
                "col_name" => "名称",
                "col_date" => "修改日期",
                "col_size" => "大小",
                "prompt_select_disk" => "从上方工具栏选择一个磁盘。",
                "err_no_everything" => "⚠ 无法连接到 Everything 搜索引擎",
                "err_no_everything_hint" => "请确保 Everything 正在运行后重试。",
                "err_no_folder_size" => "⚠ 未启用目录大小索引",
                "err_no_folder_size_hint" => "请进入 Everything: 工具 > 选项 > 索引 > 属性，\n勾选\"目录大小\"并重建索引。",
                "ctx_copy_name" => "复制名称",
                "ctx_copy_path" => "复制完整路径",
                "ctx_open_explorer" => "在资源管理器中打开",
                "ctx_delete" => "删除",
                "dlg_delete_title" => "确认删除",
                "btn_delete" => "删除",
                "btn_cancel" => "取消",
                "dlg_delete_permanent" => "彻底删除（不经过回收站）",
                _ => key,
            },
            Lang::En => match key {
                "toolbar_label" => "Disks:",
                "col_name" => "Name",
                "col_date" => "Date Modified",
                "col_size" => "Size",
                "prompt_select_disk" => "Select a disk from the toolbar above.",
                "err_no_everything" => "⚠ Failed to connect to Everything Search Engine",
                "err_no_everything_hint" => "Make sure Everything is running and try again.",
                "err_no_folder_size" => "⚠ Folder size indexing is not enabled",
                "err_no_folder_size_hint" => "Go to Everything: Tools > Options > Indexes > Properties,\nenable \"Folder size\" and rebuild the index.",
                "ctx_copy_name" => "Copy Name",
                "ctx_copy_path" => "Copy Full Path",
                "ctx_open_explorer" => "Open in Explorer",
                "ctx_delete" => "Delete",
                "dlg_delete_title" => "Confirm Delete",
                "btn_delete" => "Delete",
                "btn_cancel" => "Cancel",
                "dlg_delete_permanent" => "Permanently delete (skip Recycle Bin)",
                _ => key,
            },
        }
    }
}
