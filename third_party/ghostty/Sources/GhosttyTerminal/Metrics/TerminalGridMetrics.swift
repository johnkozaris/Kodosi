import GhosttyKit

public struct TerminalGridMetrics: Sendable, Equatable {
    public var columns: UInt16
    public var rows: UInt16
    public var widthPixels: UInt32
    public var heightPixels: UInt32
    public var cellWidthPixels: UInt32
    public var cellHeightPixels: UInt32

    public init(
        columns: UInt16,
        rows: UInt16,
        widthPixels: UInt32 = 0,
        heightPixels: UInt32 = 0,
        cellWidthPixels: UInt32 = 0,
        cellHeightPixels: UInt32 = 0
    ) {
        self.columns = columns
        self.rows = rows
        self.widthPixels = widthPixels
        self.heightPixels = heightPixels
        self.cellWidthPixels = cellWidthPixels
        self.cellHeightPixels = cellHeightPixels
    }

    /// The grid that fits into a view, with an empty edge around the text.
    public init(
        fittingWidth widthPixels: UInt32,
        height heightPixels: UInt32,
        scale: Double,
        padding: (x: Int, y: Int),
        cellWidthPixels: UInt32,
        cellHeightPixels: UInt32
    ) {
        func count(_ length: UInt32, padding: Int, cell: UInt32) -> UInt16 {
            let side = UInt32(Double(padding) * scale * TerminalConfiguration.dotsPerInch / 72)
            let room = length > 2 * side ? length - 2 * side : 0
            return UInt16(clamping: max(1, room / max(1, cell)))
        }
        self.init(
            columns: count(widthPixels, padding: padding.x, cell: cellWidthPixels),
            rows: count(heightPixels, padding: padding.y, cell: cellHeightPixels),
            widthPixels: widthPixels,
            heightPixels: heightPixels,
            cellWidthPixels: cellWidthPixels,
            cellHeightPixels: cellHeightPixels
        )
    }

    init(_ rawValue: ghostty_surface_size_s) {
        self.init(
            columns: rawValue.columns,
            rows: rawValue.rows,
            widthPixels: rawValue.width_px,
            heightPixels: rawValue.height_px,
            cellWidthPixels: rawValue.cell_width_px,
            cellHeightPixels: rawValue.cell_height_px
        )
    }
}
