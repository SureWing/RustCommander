//! Marquee selection rectangle drawn with `iced::widget::canvas`.

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Geometry, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme};

use crate::message::Message;
use crate::state::Point2;

pub struct MarqueeOverlay {
    pub origin: Point2,
    pub current: Point2,
}

impl canvas::Program<Message> for MarqueeOverlay {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let x0 = self.origin.x.min(self.current.x);
        let y0 = self.origin.y.min(self.current.y);
        let w = (self.current.x - self.origin.x).abs();
        let h = (self.current.y - self.origin.y).abs();
        if w > 1.0 && h > 1.0 {
            let rect = Path::rectangle(Point::new(x0, y0), Size::new(w, h));
            frame.fill(
                &rect,
                Color {
                    r: 0.30,
                    g: 0.55,
                    b: 1.0,
                    a: 0.18,
                },
            );
            frame.stroke(
                &rect,
                Stroke::default()
                    .with_color(Color {
                        r: 0.30,
                        g: 0.55,
                        b: 1.0,
                        a: 0.90,
                    })
                    .with_width(1.2),
            );
        }
        vec![frame.into_geometry()]
    }
}

pub fn view(origin: Point2, current: Point2) -> Element<'static, Message> {
    Canvas::new(MarqueeOverlay { origin, current })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
