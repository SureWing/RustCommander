fn main() {
    // gpui 0.3.0 already embeds `gpui.manifest.xml` (PerMonitorV2, SegmentHeap,
    // Common-Controls 6.0) via its default `windows-manifest` feature.
    // Adding a second /MANIFEST:EMBED resource here causes CVTRES CVT1100.
    // Long paths (>260 chars) are handled explicitly in `rc-vfs::local::normalize_long_path`.
}
