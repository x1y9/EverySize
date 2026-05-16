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
                "ctx_recycle_bin" => "移动到回收站",
                "ctx_delete_permanent" => "永久删除",
                _ => key,
            },
            Lang::En => match key {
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
                "ctx_recycle_bin" => "Move to Recycle Bin",
                "ctx_delete_permanent" => "Permanently Delete",
                _ => key,
            },
        }
    }
}
