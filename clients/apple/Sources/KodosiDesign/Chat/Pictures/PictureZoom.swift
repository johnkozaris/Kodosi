import CoreGraphics

/// The room for a picture, and its size there without zoom.
struct PicturePlace {
    let room: CGRect
    let fitted: CGSize
    /// The zoom at which one pixel of the picture is one of the screen.
    var natural: CGFloat = 1

    /// The zoom of a double tap. A long picture is a strip in its place, so it gets as wide as the room or as itself.
    var near: CGFloat {
        max(2.5, min(natural, max(room.width / fitted.width, room.height / fitted.height)))
    }

    var most: CGFloat {
        max(4, natural * 2)
    }
}

/// How large a picture is in its place, and how far it was moved there.
struct PictureZoom: Equatable {
    private(set) var scale: CGFloat = 1
    private(set) var offset = CGSize.zero

    var zoomed: Bool {
        scale > 1.01
    }

    mutating func toggle(at point: CGPoint, in place: PicturePlace?) {
        if zoomed {
            self = Self()
        } else if let place {
            zoom(to: place.near, at: point, in: place)
        }
    }

    mutating func zoom(to scale: CGFloat, at point: CGPoint, in place: PicturePlace) {
        self = scaled(to: min(max(scale, 1), place.most), at: point, in: place)
        move(from: offset, by: .zero, in: place)
    }

    /// Follows two fingers, with resistance beyond the smallest and the largest size.
    func pinched(by magnification: CGFloat, at point: CGPoint, in place: PicturePlace) -> Self {
        let (wanted, most) = (scale * magnification, place.most)
        let next = wanted < 1 ? 1 - (1 - wanted) * 0.4 : wanted > most ? most + (wanted - most) * 0.3 : wanted
        return scaled(to: next, at: point, in: place)
    }

    mutating func settle(in place: PicturePlace?) {
        guard let place, zoomed else { return self = Self() }
        scale = min(scale, place.most)
        move(from: offset, by: .zero, in: place)
    }

    /// Moves the picture from where it stood, up to its edges. One that `stretches` goes beyond them with resistance.
    mutating func move(from base: CGSize, by way: CGSize, in place: PicturePlace, stretches: Bool = false) {
        func moved(_ way: CGFloat, _ picture: CGFloat, _ room: CGFloat) -> CGFloat {
            let reach = max(0, (picture * scale - room) / 2)
            return stretches ? way.stretched(beyond: reach, in: room) : min(max(way, -reach), reach)
        }
        offset = CGSize(width: moved(base.width + way.width, place.fitted.width, place.room.width),
                        height: moved(base.height + way.height, place.fitted.height, place.room.height))
    }

    /// The point of the picture under the pointer or the fingers stays where it is.
    private func scaled(to next: CGFloat, at point: CGPoint, in place: PicturePlace) -> Self {
        let anchor = CGSize(width: point.x - place.room.midX, height: point.y - place.room.midY)
        let ratio = next / scale
        return Self(scale: next, offset: CGSize(width: anchor.width - (anchor.width - offset.width) * ratio,
                                                height: anchor.height - (anchor.height - offset.height) * ratio))
    }
}

extension CGFloat {
    /// Less and less of a way that goes beyond a limit.
    func stretched(beyond limit: CGFloat = 0, in room: CGFloat) -> CGFloat {
        let over = abs(self) - limit
        guard over > 0 else { return self }
        return (limit + over * room * 0.55 / (room + 0.55 * over)) * (self < 0 ? -1 : 1)
    }
}
