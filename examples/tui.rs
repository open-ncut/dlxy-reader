use std::borrow::Cow;
use std::num::NonZeroUsize;
use std::ops::{Deref, DerefMut};

use anyhow::{Context, Result, bail};
use chrono::Local;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use dlxy_reader::{Post, SyncConfig, XiaoquanClient};
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};

struct TerminalGuard(DefaultTerminal);

impl Deref for TerminalGuard {
    type Target = DefaultTerminal;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for TerminalGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

struct App {
    posts: Vec<Post>,
    list_state: ListState,
    focus_detail: bool,
    detail_scroll: u16,
    detail_max_scroll: u16,
    should_quit: bool,
}

impl App {
    fn new(posts: Vec<Post>) -> Self {
        let mut list_state = ListState::default();
        if !posts.is_empty() {
            list_state.select(Some(0));
        }
        Self {
            posts,
            list_state,
            focus_detail: false,
            detail_scroll: 0,
            detail_max_scroll: 0,
            should_quit: false,
        }
    }

    fn selected_post(&self) -> Option<&Post> {
        self.list_state.selected().and_then(|i| self.posts.get(i))
    }

    fn move_selection(&mut self, delta: isize) {
        if self.posts.is_empty() {
            return;
        }
        let cur = self.list_state.selected().unwrap_or(0);
        let next = cur.saturating_add_signed(delta).min(self.posts.len() - 1);
        self.list_state.select(Some(next));
        self.detail_scroll = 0;
    }

    fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('c') {
            self.should_quit = true;
            return;
        }
        match code {
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Tab => self.focus_detail = !self.focus_detail,
            KeyCode::Char('j') | KeyCode::Down => {
                if self.focus_detail {
                    self.detail_scroll = self
                        .detail_scroll
                        .saturating_add(1)
                        .min(self.detail_max_scroll);
                } else {
                    self.move_selection(1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if self.focus_detail {
                    self.detail_scroll = self.detail_scroll.saturating_sub(1);
                } else {
                    self.move_selection(-1);
                }
            }
            _ => {}
        }
    }

    fn draw(&mut self, frame: &mut Frame) {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(5), Constraint::Length(1)])
            .split(frame.area());
        let panes = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(40), Constraint::Percentage(60)])
            .split(rows[0]);

        let items: Vec<ListItem<'_>> = self.posts.iter().map(post_list_item).collect();
        let list = List::new(items)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(border_style(!self.focus_detail))
                    .title(format!("时间线 ({})", self.posts.len())),
            )
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("▶ ");
        frame.render_stateful_widget(list, panes[0], &mut self.list_state);

        let detail_lines = self
            .selected_post()
            .map_or_else(|| vec![Line::from("暂无帖子")], build_detail_lines);
        let inner_w = usize::from(panes[1].width.saturating_sub(2));
        let inner_h = panes[1].height.saturating_sub(2);
        let total_lines = if inner_w > 0 {
            let count: usize = detail_lines
                .iter()
                .map(|l| l.width().div_ceil(inner_w).max(1))
                .sum();
            u16::try_from(count).unwrap_or(u16::MAX)
        } else {
            0
        };
        let max_scroll = total_lines.saturating_sub(inner_h);
        let scroll = self.detail_scroll.min(max_scroll);

        let detail = Paragraph::new(detail_lines)
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(border_style(self.focus_detail))
                    .title("帖子详情"),
            );
        frame.render_widget(detail, panes[1]);
        self.detail_max_scroll = max_scroll;
        self.detail_scroll = scroll;

        let help = Paragraph::new(" j/k: 移动/滚动  Tab: 切换焦点  q: 退出")
            .style(Style::default().fg(Color::Gray));
        frame.render_widget(help, rows[1]);
    }
}

fn border_style(focused: bool) -> Style {
    Style::default().fg(if focused {
        Color::Cyan
    } else {
        Color::DarkGray
    })
}

fn display_title(post: &Post) -> Cow<'_, str> {
    if let Some(title) = post.title.as_deref().map(str::trim)
        && !title.is_empty()
    {
        return Cow::Borrowed(title);
    }
    let first_line = post
        .content
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("(无正文)");
    match first_line.char_indices().nth(36) {
        Some((idx, _)) => Cow::Owned(format!("{}…", &first_line[..idx])),
        None => Cow::Borrowed(first_line),
    }
}

fn post_list_item(post: &Post) -> ListItem<'_> {
    let time = post.created_at.with_timezone(&Local).format("%m-%d %H:%M");
    let line1 = Line::from(Span::styled(
        display_title(post),
        Style::default().add_modifier(Modifier::BOLD),
    ));
    let line2 = Line::from(Span::styled(
        format!("{time} · {} · 评论 {}", post.author, post.comment_count),
        Style::default().fg(Color::DarkGray),
    ));
    ListItem::new(vec![line1, line2])
}

fn build_detail_lines(post: &Post) -> Vec<Line<'_>> {
    let mut lines = vec![
        Line::from(Span::styled(
            post.title.as_deref().unwrap_or("(无标题)"),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            format!(
                "作者: {}   时间: {}   ID: {}",
                post.author,
                post.created_at
                    .with_timezone(&Local)
                    .format("%Y-%m-%d %H:%M"),
                post.id
            ),
            Style::default().fg(Color::DarkGray),
        )),
        Line::from(""),
    ];
    lines.extend(post.content.lines().map(Line::from));

    if !post.images.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("附件图片 ({}):", post.images.len()),
            Style::default().fg(Color::Yellow),
        )));
        lines.extend(
            post.images
                .iter()
                .map(|img| Line::from(format!("  • {img}"))),
        );
    }

    if !post.comments.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("─── 评论 ({}) ───", post.comments.len()),
            Style::default().fg(Color::Magenta),
        )));
        for c in &post.comments {
            lines.push(Line::from(Span::styled(
                format!(
                    "{} ({})",
                    c.author,
                    c.created_at.with_timezone(&Local).format("%m-%d %H:%M")
                ),
                Style::default().fg(Color::Green),
            )));
            lines.push(Line::from(format!("  {}", c.content)));
        }
    }
    lines
}

fn parse_config() -> Result<SyncConfig> {
    let mut config = SyncConfig::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--school-id" => {
                config.school_id = args
                    .next()
                    .context("missing value for --school-id")?
                    .parse()?;
            }
            "--topic-id" => {
                config.topic_id = args
                    .next()
                    .context("missing value for --topic-id")?
                    .parse()?;
            }
            "--pages" => {
                config.pages = args
                    .next()
                    .context("missing value for --pages")?
                    .parse::<NonZeroUsize>()?;
            }
            "--with-comments" => config.with_comments = true,
            other => bail!("unknown argument: {other}"),
        }
    }
    Ok(config)
}

fn main() -> Result<()> {
    let config = parse_config()?;
    let posts = XiaoquanClient::new(config)?.fetch()?;

    let mut terminal = TerminalGuard(ratatui::init());
    let mut app = App::new(posts);
    loop {
        terminal.draw(|frame| app.draw(frame))?;
        if app.should_quit {
            break;
        }
        if let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            app.handle_key(key.code, key.modifiers);
        }
    }
    Ok(())
}
