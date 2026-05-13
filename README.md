<h1 align="center">EverySize</h1>

<p align="center">
  <a href="#english">English</a> · <a href="#chinese">中文</a>
</p>

---

<a id="english"></a>
## English

EverySize is a Windows desktop tool that uses the [Everything](https://www.voidtools.com/) search engine to browse local disk directories in real time and view file/folder sizes.

### Features

- **Tree directory browsing** — Select a drive, expand folders recursively with lazy loading
- **File size & modification time** — Auto-converts between B / KB / MB / GB / TB
- **Sortable list** — Click column headers (Name, Size, Date Modified) to sort; folders always stay on top
- **Context menu** — Copy name, copy full path, open in Explorer, delete (to Recycle Bin)
- **Delete confirmation** — Centered confirmation dialog on delete
- **Chinese / English UI** — Switches automatically based on system language

### System Requirements

- **Windows 7 or later**
- **[Everything](https://www.voidtools.com/) search engine** installed and running (recommended 1.4.1.1032+)
- **Enable "Folder Size" indexing in Everything**:
  1. Open Everything → **Tools** → **Options**
  2. Select **Index** → **Properties** on the left
  3. Check **Folder Size**, then click **OK**
  4. Wait for the index to rebuild

### Usage

1. Make sure Everything is running
2. Run `EverySize.exe`
3. Select a disk (C:, D:, etc.) from the dropdown in the top toolbar
4. Click the ▶ arrow next to a folder to expand it
5. Right-click a file or folder for more actions

### Build

If you have a Rust development environment, you can compile it yourself:

```
cargo build --release
```

The executable will be located at `target/release/`.

---

<a id="chinese"></a>
## 中文

EverySize 是一款 Windows 桌面工具，通过 [Everything](https://www.voidtools.com/) 搜索引擎实时浏览本地磁盘目录并查看文件和文件夹大小。

### 功能

- **树形目录浏览** — 点选驱动器，逐层展开文件夹，懒加载子节点
- **显示文件大小和修改时间** — 大小自动转换为 B / KB / MB / GB / TB
- **可排序列表** — 点击列标题（名称、大小、修改日期）排序，文件夹始终排在文件上方
- **右键菜单** — 复制名称、复制完整路径、在资源管理器中定位、删除（移入回收站）
- **删除确认框** — 删除操作弹出居中确认对话框
- **中文 / 英文界面** — 自动根据系统语言切换

### 系统要求

- **Windows 7 及以上**
- **[Everything](https://www.voidtools.com/) 搜索引擎** 已安装并运行（推荐 1.4.1.1032 或更新版本）
- **Everything 需要开启"文件夹大小"索引**：
  1. 打开 Everything → **工具** → **选项**
  2. 左侧选择 **索引** → **属性**
  3. 勾选 **文件夹大小**，然后点击 **确定**
  4. 等待索引重建完成

### 使用

1. 确保 Everything 已启动
2. 运行 `EverySize.exe`
3. 在顶部工具栏下拉菜单选择一个磁盘（C:、D: 等）
4. 点击文件夹左侧的 ▶ 箭头展开目录
5. 右键点击文件或文件夹可使用更多操作

### 构建

如果你有 Rust 开发环境，也可以自行编译：

```
cargo build --release
```

生成 exe 位于 `target/release/`。
