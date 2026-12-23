#include "terminal/TerminalImages.hpp"

#include <algorithm>
#include <tuple>
#include <utility>
#include <vector>

namespace kodosi {
namespace {

QImage convert(const GhosttyString& data, std::uint32_t width, std::uint32_t height, GhosttyKittyImageFormat format)
{
    const auto from = [&](std::size_t bytesPerPixel, QImage::Format source, QImage::Format target) {
        if (data.len != static_cast<std::size_t>(width) * height * bytesPerPixel)
            return QImage {};
        const QImage pixels(data.ptr, static_cast<int>(width), static_cast<int>(height),
            static_cast<qsizetype>(width * bytesPerPixel), source);
        return pixels.convertToFormat(target);
    };
    switch (format) {
    case GHOSTTY_KITTY_IMAGE_FORMAT_RGB:
        return from(3, QImage::Format_RGB888, QImage::Format_RGBX8888);
    case GHOSTTY_KITTY_IMAGE_FORMAT_RGBA:
        return from(4, QImage::Format_RGBA8888, QImage::Format_RGBA8888_Premultiplied);
    case GHOSTTY_KITTY_IMAGE_FORMAT_GRAY:
        return from(1, QImage::Format_Grayscale8, QImage::Format_RGBX8888);
    case GHOSTTY_KITTY_IMAGE_FORMAT_GRAY_ALPHA: {
        // Qt has no format with one byte of gray and one of alpha.
        QByteArray colors;
        colors.reserve(static_cast<qsizetype>(data.len * 2));
        for (std::size_t at = 0; at + 1 < data.len; at += 2)
            colors.append(3, static_cast<char>(data.ptr[at])).append(static_cast<char>(data.ptr[at + 1]));
        const GhosttyString rgba { .ptr = reinterpret_cast<const std::uint8_t*>(colors.constData()),
            .len = static_cast<std::size_t>(colors.size()) };
        return convert(rgba, width, height, GHOSTTY_KITTY_IMAGE_FORMAT_RGBA);
    }
    default:
        return {};
    }
}

TerminalImagePlacement::Layer layer(GhosttyImageLayer value)
{
    switch (value) {
    case GHOSTTY_IMAGE_LAYER_BELOW_BACKGROUND:
        return TerminalImagePlacement::Layer::BelowBackground;
    case GHOSTTY_IMAGE_LAYER_BELOW_TEXT:
        return TerminalImagePlacement::Layer::BelowText;
    default:
        return TerminalImagePlacement::Layer::AboveText;
    }
}

}

QVector<TerminalImagePlacement> TerminalImages::capture(GhosttyTerminal terminal, GhosttyRenderState renderState)
{
    std::uint64_t generation = 0;
    const auto known = ghostty_render_state_get(renderState, GHOSTTY_RENDER_STATE_DATA_IMAGE_PLACEMENTS_GENERATION, &generation);
    if (known == GHOSTTY_SUCCESS && generation != 0 && generation == m_generation)
        return m_placements;
    auto previous = std::exchange(m_pixels, {});
    m_placements.clear();
    m_generation = 0;
    if (known != GHOSTTY_SUCCESS || generation == 0)
        return {};
    GhosttyKittyGraphics graphics = nullptr;
    std::uint16_t columns = 0;
    std::uint16_t rows = 0;
    std::uint32_t widthPixels = 0;
    std::uint32_t heightPixels = 0;
    const auto measured = each(ghostty_terminal_get, terminal,
        { { GHOSTTY_TERMINAL_DATA_KITTY_GRAPHICS, &graphics }, { GHOSTTY_TERMINAL_DATA_COLS, &columns },
            { GHOSTTY_TERMINAL_DATA_ROWS, &rows }, { GHOSTTY_TERMINAL_DATA_WIDTH_PX, &widthPixels },
            { GHOSTTY_TERMINAL_DATA_HEIGHT_PX, &heightPixels } });
    if (measured != GHOSTTY_SUCCESS || graphics == nullptr || columns == 0 || rows == 0 || widthPixels < columns || heightPixels < rows)
        return {};
    const auto cellWidth = static_cast<qreal>(widthPixels / columns);
    const auto cellHeight = static_cast<qreal>(heightPixels / rows);
    if (!m_iterator && ghostty_render_state_image_iterator_new(nullptr, std::out_ptr(m_iterator)) != GHOSTTY_SUCCESS)
        return {};
    auto* iterator = m_iterator.get();
    if (ghostty_render_state_get(renderState, GHOSTTY_RENDER_STATE_DATA_IMAGE_ITERATOR, &iterator) != GHOSTTY_SUCCESS)
        return {};

    struct Placed {
        TerminalImagePlacement placement;
        std::int32_t z;
        std::uint32_t imageId;
    };
    std::vector<Placed> placed;
    while (ghostty_render_state_image_iterator_next(iterator)) {
        auto protocol = GHOSTTY_IMAGE_PROTOCOL_KITTY;
        auto drawLayer = GHOSTTY_IMAGE_LAYER_ABOVE_TEXT;
        std::uint32_t imageId = 0;
        std::int32_t z = 0;
        std::int32_t column = 0;
        std::int32_t row = 0;
        std::uint32_t offsetX = 0;
        std::uint32_t offsetY = 0;
        std::uint32_t width = 0;
        std::uint32_t height = 0;
        std::uint32_t sourceX = 0;
        std::uint32_t sourceY = 0;
        std::uint32_t sourceWidth = 0;
        std::uint32_t sourceHeight = 0;
        const auto read = each(ghostty_render_state_image_get, iterator,
            { { GHOSTTY_RENDER_STATE_IMAGE_DATA_PROTOCOL, &protocol }, { GHOSTTY_RENDER_STATE_IMAGE_DATA_LAYER, &drawLayer },
                { GHOSTTY_RENDER_STATE_IMAGE_DATA_IMAGE_ID, &imageId }, { GHOSTTY_RENDER_STATE_IMAGE_DATA_Z, &z },
                { GHOSTTY_RENDER_STATE_IMAGE_DATA_VIEWPORT_COL, &column }, { GHOSTTY_RENDER_STATE_IMAGE_DATA_VIEWPORT_ROW, &row },
                { GHOSTTY_RENDER_STATE_IMAGE_DATA_CELL_OFFSET_X, &offsetX }, { GHOSTTY_RENDER_STATE_IMAGE_DATA_CELL_OFFSET_Y, &offsetY },
                { GHOSTTY_RENDER_STATE_IMAGE_DATA_PIXEL_WIDTH, &width }, { GHOSTTY_RENDER_STATE_IMAGE_DATA_PIXEL_HEIGHT, &height },
                { GHOSTTY_RENDER_STATE_IMAGE_DATA_SOURCE_X, &sourceX }, { GHOSTTY_RENDER_STATE_IMAGE_DATA_SOURCE_Y, &sourceY },
                { GHOSTTY_RENDER_STATE_IMAGE_DATA_SOURCE_WIDTH, &sourceWidth },
                { GHOSTTY_RENDER_STATE_IMAGE_DATA_SOURCE_HEIGHT, &sourceHeight } });
        if (read != GHOSTTY_SUCCESS || protocol != GHOSTTY_IMAGE_PROTOCOL_KITTY || width == 0 || height == 0)
            continue;
        const auto image = ghostty_kitty_graphics_image(graphics, imageId);
        auto pixels = image == nullptr ? QImage {} : this->pixels(image, previous);
        if (pixels.isNull())
            continue;
        placed.push_back({
            .placement = {
                .pixels = std::move(pixels),
                .source = QRect(static_cast<int>(sourceX), static_cast<int>(sourceY), static_cast<int>(sourceWidth),
                    static_cast<int>(sourceHeight)),
                .bounds = QRectF(column + offsetX / cellWidth, row + offsetY / cellHeight, width / cellWidth, height / cellHeight),
                .layer = layer(drawLayer),
            },
            .z = z,
            .imageId = imageId,
        });
    }
    std::ranges::stable_sort(
        placed, {}, [](const Placed& entry) { return std::tuple { entry.placement.layer, entry.z, entry.imageId }; });
    for (auto& entry : placed)
        m_placements.push_back(std::move(entry.placement));
    m_generation = generation;
    return m_placements;
}

QImage TerminalImages::pixels(GhosttyKittyGraphicsImage image, Cache& previous)
{
    std::uint32_t id = 0;
    std::uint64_t generation = 0;
    if (each(ghostty_kitty_graphics_image_get, image,
            { { GHOSTTY_KITTY_GRAPHICS_IMAGE_DATA_ID, &id }, { GHOSTTY_KITTY_GRAPHICS_IMAGE_DATA_GENERATION, &generation } })
        != GHOSTTY_SUCCESS)
        return {};
    if (const auto shown = m_pixels.find(id); shown != m_pixels.end())
        return shown->second.image;
    if (const auto known = previous.find(id); known != previous.end() && known->second.generation == generation)
        return m_pixels.emplace(id, std::move(known->second)).first->second.image;
    std::uint32_t width = 0;
    std::uint32_t height = 0;
    auto format = GHOSTTY_KITTY_IMAGE_FORMAT_RGBA;
    GhosttyString data {};
    const auto read = each(ghostty_kitty_graphics_image_get, image,
        { { GHOSTTY_KITTY_GRAPHICS_IMAGE_DATA_WIDTH, &width }, { GHOSTTY_KITTY_GRAPHICS_IMAGE_DATA_HEIGHT, &height },
            { GHOSTTY_KITTY_GRAPHICS_IMAGE_DATA_FORMAT, &format }, { GHOSTTY_KITTY_GRAPHICS_IMAGE_DATA_PIXELS, &data } });
    if (read != GHOSTTY_SUCCESS || data.ptr == nullptr)
        return {};
    auto converted = convert(data, width, height, format);
    if (converted.isNull())
        return {};
    return m_pixels.emplace(id, Pixels { generation, std::move(converted) }).first->second.image;
}

}
