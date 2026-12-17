use super::Theme;
use crate::model::Model;
use crate::util::*;
use mpd::State::*;
use ratatui::prelude::Constraint::*;
use ratatui::prelude::*;
use ratatui::style::Styled;
use ratatui::widgets::*;
use std::cmp::Ordering;

const PLAYBACK_MAX_WIDTH: u16 = 20;
const VOLUME_BOX_WIDTH: u16 = 8;

pub fn format_status<'a>(state: bool, on: &'a str, off: &'a str) -> &'a str {
    if state {
        on
    } else {
        off
    }
}

pub fn render_status(
    model: &mut Model,
    frame: &mut Frame,
    area: Rect,
    theme: &Theme,
) {
    let (playback, playback_style) = match model.status.state {
        Play => ("[playing]", theme.status_playing),
        Pause => ("[paused]", theme.status_paused),
        Stop => ("[stopped]", theme.status_stopped),
    };
    let progress = match model.status.state {
        Play | Pause => format_progress(&model.status),
        Stop => String::new(),
    };
    let playback_width = progress.len().max(playback.len()) as u16;
    let mut top = vec![
        Cell::from(progress),
        Cell::from(
            match (&model.error, &model.currentsong) {
                (Some(error), _) => Line::from(error.clone()),
                (_, Some(song)) => Line::from(
                    song.title.clone().unwrap_or("<TITLE NOT FOUND>".into()),
                ),
                (_, None) => Line::from("祈"),
            }
            .centered()
            .set_style(theme.status_title),
        ),
        Cell::from(Line::from("⎡r z s c⎤").right_aligned()),
    ];
    let mut bottom = vec![
        Cell::from(Text::from(playback).style(playback_style)),
        Cell::from(
            match &model.currentsong {
                Some(song) => Line::from(vec![
                    Span::from(
                        song.artist
                            .clone()
                            .unwrap_or("<ARTIST NOT FOUND>".into()),
                    )
                    .style(theme.status_artist),
                    Span::from(format!(
                        " ({})",
                        song_album(song)
                            .cloned()
                            .unwrap_or("<ALBUM NOT FOUND>".into())
                    ))
                    .style(theme.status_album),
                ]),
                None => "いのり".into(),
            }
            .centered(),
        ),
        Cell::from(
            Line::from(format!(
                "⎣{} {} {} {}⎦",
                format_status(
                    model.status.repeat,
                    &model.config.status_indicator_enabled,
                    &model.config.status_indicator_disabled
                ),
                format_status(
                    model.status.random,
                    &model.config.status_indicator_enabled,
                    &model.config.status_indicator_disabled
                ),
                format_status(
                    model.status.single,
                    &model.config.status_indicator_enabled,
                    &model.config.status_indicator_disabled
                ),
                format_status(
                    model.status.consume,
                    &model.config.status_indicator_enabled,
                    &model.config.status_indicator_disabled
                )
            ))
            .right_aligned(),
        ),
    ];
    let mut widths = vec![Max(PLAYBACK_MAX_WIDTH), Min(10), Max(20)];
    if let Some(feedback) = &model.volume_feedback {
        let symbol = match feedback.change {
            Ordering::Greater => '↑',
            Ordering::Less => '↓',
            Ordering::Equal => '=',
        };
        let percentage = format!("{}%", feedback.volume);
        let percentage_width = usize::from(VOLUME_BOX_WIDTH - 3);
        top.insert(1, Cell::from("⎡volume⎤"));
        bottom.insert(
            1,
            Cell::from(format!("⎣{symbol}{percentage:^percentage_width$}⎦")),
        );
        widths[0] = Length(playback_width.min(PLAYBACK_MAX_WIDTH));
        widths[1] = Min(8);
        widths.insert(1, Length(VOLUME_BOX_WIDTH));
    }
    let w = Table::new([Row::new(top), Row::new(bottom)], widths)
        .block(Block::bordered().border_type(BorderType::Rounded));
    frame.render_widget(w, area);
}
