# RustCommander Roadmap

Every Phase 2/3 feature maps onto an extension point reserved in the MVP crate layout:

| Feature | Target Phase | Reserved Extension Point |
| :--- | :--- | :--- |
| Outbound OS drag-out (Windows OLE `DoDragDrop`, macOS/Linux drag source) | Phase 2 | `rc-platform` drag source module + `rc-ui::pane_view` pointer state machine |
| Thumbnail / Grid view | Phase 2 | `rc-ui::pane_view` view mode enum + background thumbnail cache |
| Built-in Quick Preview panel (images, text/code, metadata) | Phase 2 | `rc-ui::workspace_view` collapsible right panel + `rc-core` preview loader |
| XYplorer color labels & file tags | Phase 2 | `rc-core::config` tag store keyed by path + `FileEntry` tag badge rendering |
| Archive virtual directories (ZIP / TAR / 7z) | Phase 2 | `rc-vfs::VfsPath::Archive` + `rc-vfs::FileSystem` impl |
| Multi-Rename Tool (`Ctrl+M`) | Phase 2 | `rc-core` rename pipeline with regex/template/counter preview + `rc-ui` modal |
| Directory Compare & Sync | Phase 2 | `rc-core` diff engine comparing `DualPaneModel` left/right trees |
| Undo stack (`Ctrl+Z`) | Phase 2 | `rc-core::transfer` journal recording reversible rename/move/trash ops |
| Remote VFS (SFTP / WebDAV / FTP) | Phase 3 | `rc-vfs::VfsPath::Remote` + async `FileSystem` crate/module |
| System shell extension icons cached async | Phase 3 | `rc-platform` icon cache + `rc-ui` icon lookup |
| Custom external toolbars & user commands | Phase 3 | `rc-core::keymap::Action` extension + TOML toolbar definition |
