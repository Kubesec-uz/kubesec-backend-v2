//! One chat socket: the ticket, the welcome, the client's messages and the hub's pushes. The
//! messages are in [`crate::chat`]; close codes are in its module documentation.

use std::collections::HashSet;
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket};
use futures::{SinkExt, StreamExt};
use platform::time_fmt::rfc3339;
use time::OffsetDateTime;
use tokio::sync::mpsc;
use uuid::Uuid;

use super::chat_db::{role, sees};
use super::http::LiveState;
use super::hub::{BusEvent, JoinError, Limit, Push, Seat};
use crate::app::{Lecture, LiveAdmin as _};
use crate::chat::{
    ChatAuthor, ChatClientMessage, ChatErrorCode, ChatQuestion, ChatServerMessage, QuestionStatus,
};
use crate::domain::{LectureState, LiveAccess};

/// Messages on `welcome`.
pub(crate) const WELCOME_HISTORY: i64 = 50;
/// A socket that sends nothing (not even `ping`, every 25 s) for this long is closed.
const IDLE: Duration = Duration::from_secs(90);

const CLOSE_BAD_TICKET: u16 = 4401;
const CLOSE_NO_ACCESS: u16 = 4403;
const CLOSE_NO_LESSON: u16 = 4404;
const CLOSE_CANCELLED: u16 = 4410;
const CLOSE_TOO_MANY: u16 = 4429;
const CLOSE_GOING_AWAY: u16 = 1001;
const CLOSE_ERROR: u16 = 1011;

/// Serves a socket until it closes.
pub(crate) async fn run(mut socket: WebSocket, state: LiveState, lecture: Uuid, ticket: String) {
    match Session::open(state, lecture, &ticket).await {
        Ok((session, viewers)) => session.serve(socket, viewers).await,
        Err(code) => {
            let _ = socket.send(close(code)).await;
        }
    }
}

fn close(code: u16) -> Message {
    Message::Close(Some(CloseFrame {
        code,
        reason: Utf8Bytes::from_static(""),
    }))
}

fn text(message: &ChatServerMessage) -> Option<Message> {
    serde_json::to_string(message)
        .ok()
        .map(|json| Message::Text(json.into()))
}

fn error(code: ChatErrorCode, client_id: Option<String>) -> ChatServerMessage {
    ChatServerMessage::Error {
        code,
        client_id,
        retry_after_ms: None,
    }
}

fn internal(error: &anyhow::Error) -> u16 {
    tracing::error!(error = %format!("{error:#}"), "live chat socket failed");
    CLOSE_ERROR
}

/// Text of 1 to `max` characters after trimming.
fn clean(text: &str, max: usize) -> Option<&str> {
    let text = text.trim();
    (!text.is_empty() && text.chars().count() <= max).then_some(text)
}

/// When a mute "for the rest of the lesson" is shown to end: the planned end, or an hour from
/// now when that has passed. The mute itself has no end (D-93).
pub(crate) fn mute_shown_until(lecture: &Lecture, until: Option<OffsetDateTime>) -> String {
    let now = OffsetDateTime::now_utc();
    let planned = lecture.starts_at + time::Duration::minutes(i64::from(lecture.duration_min));
    rfc3339(until.unwrap_or(if planned > now {
        planned
    } else {
        now + time::Duration::hours(1)
    }))
}

/// What a client message leads to: a reply to this socket, and maybe closing it.
type Reply = Result<Option<ChatServerMessage>, u16>;

struct Session {
    state: LiveState,
    lecture: Lecture,
    author: Option<ChatAuthor>,
    moderator: bool,
    voted: HashSet<Uuid>,
    _seat: Seat,
    rx: mpsc::Receiver<Push>,
}

impl Session {
    /// Checks the ticket and the access rule, and takes a seat in the lesson's room.
    async fn open(state: LiveState, id: Uuid, token: &str) -> Result<(Self, i32), u16> {
        let ticket = state
            .chat
            .redeem(token)
            .await
            .map_err(|e| internal(&e))?
            .filter(|t| t.lecture == id)
            .ok_or(CLOSE_BAD_TICKET)?;
        let lecture = state
            .db
            .lecture(id)
            .await
            .map_err(|e| internal(&anyhow::anyhow!("{e}")))?
            .ok_or(CLOSE_NO_LESSON)?;
        if lecture.state == LectureState::Cancelled {
            return Err(CLOSE_CANCELLED);
        }
        let user = ticket.user.as_ref().map(|u| u.id);
        let teacher = user == Some(lecture.teacher_id);
        let moderator = teacher || ticket.admin;
        if !Self::allowed(&state, &lecture, user, moderator)
            .await
            .map_err(|e| internal(&e))?
        {
            return Err(CLOSE_NO_ACCESS);
        }
        let (seat, rx, viewers) = state
            .chat
            .join(id, user, lecture.state)
            .await
            .map_err(|e| match e {
                JoinError::TooMany => CLOSE_TOO_MANY,
                JoinError::Unavailable(e) => internal(&e),
            })?;
        if let Some(user) = user
            && lecture.state == LectureState::Live
            && let Err(e) = state.db.attend(id, user).await
        {
            tracing::warn!(error = %format!("{e:#}"), "attendance not recorded");
        }
        let author = ticket.user.map(|u| ChatAuthor {
            id: u.id,
            name: u.name,
            role: role(teacher, ticket.admin),
        });
        let session = Self {
            state,
            lecture,
            author,
            moderator,
            voted: HashSet::new(),
            _seat: seat,
            rx,
        };
        Ok((session, viewers))
    }

    /// The access rule, with class membership asked now.
    async fn allowed(
        state: &LiveState,
        lecture: &Lecture,
        user: Option<Uuid>,
        moderator: bool,
    ) -> anyhow::Result<bool> {
        let insider = match (lecture.access, lecture.class_id, user) {
            _ if moderator => true,
            (LiveAccess::Class, Some(class), Some(user)) => {
                state.classroom.role(class, user).await?.is_some()
            }
            _ => false,
        };
        Ok(lecture.access.denial(user.is_some(), insider).is_none())
    }

    fn user(&self) -> Option<Uuid> {
        self.author.as_ref().map(|a| a.id)
    }

    async fn welcome(&mut self, viewers: i32) -> anyhow::Result<ChatServerMessage> {
        let db = &self.state.db;
        let id = self.lecture.id;
        let muted = match self.user() {
            Some(user) => db.muted(id, user).await?,
            None => None,
        };
        let questions = db.questions_for(id, self.user(), self.moderator).await?;
        self.voted = questions.iter().filter(|q| q.voted).map(|q| q.id).collect();
        Ok(ChatServerMessage::Welcome {
            you: self.author.clone(),
            can_post: self.author.is_some()
                && self.lecture.state == LectureState::Live
                && muted.is_none(),
            can_moderate: self.moderator,
            muted_until: muted.map(|until| mute_shown_until(&self.lecture, until)),
            state: self.lecture.state,
            viewers,
            pinned: db.pinned(id).await?,
            history: db.recent_messages(id, WELCOME_HISTORY).await?,
            questions,
        })
    }

    async fn serve(mut self, socket: WebSocket, viewers: i32) {
        let (mut sink, mut stream) = socket.split();
        let welcome = match self.welcome(viewers).await {
            Ok(welcome) => welcome,
            Err(e) => {
                let _ = sink.send(close(internal(&e))).await;
                return;
            }
        };
        if let Some(frame) = text(&welcome)
            && sink.send(frame).await.is_err()
        {
            return;
        }
        let idle = tokio::time::sleep(IDLE);
        tokio::pin!(idle);
        loop {
            let outcome: Result<Vec<ChatServerMessage>, u16> = tokio::select! {
                frame = stream.next() => match frame {
                    Some(Ok(Message::Text(body))) => {
                        idle.as_mut().reset(tokio::time::Instant::now() + IDLE);
                        self.client(body.as_str()).await.map(|r| r.into_iter().collect())
                    }
                    Some(Ok(Message::Binary(_))) => {
                        idle.as_mut().reset(tokio::time::Instant::now() + IDLE);
                        Ok(vec![error(ChatErrorCode::BadMessage, None)])
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {
                        idle.as_mut().reset(tokio::time::Instant::now() + IDLE);
                        Ok(Vec::new())
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                },
                push = self.rx.recv() => match push {
                    Some(push) => self.push(push),
                    None => Err(CLOSE_GOING_AWAY),
                },
                () = &mut idle => Err(CLOSE_GOING_AWAY),
            };
            match outcome {
                Ok(messages) => {
                    for message in messages {
                        let Some(frame) = text(&message) else {
                            continue;
                        };
                        if sink.send(frame).await.is_err() {
                            return;
                        }
                    }
                }
                Err(code) => {
                    let _ = sink.send(close(code)).await;
                    return;
                }
            }
        }
    }

    /// What this socket sends for a push of the hub.
    fn push(&mut self, push: Push) -> Result<Vec<ChatServerMessage>, u16> {
        let event = match push {
            Push::Close(code) => return Err(code),
            Push::Viewers(count) => return Ok(vec![ChatServerMessage::Viewers { count }]),
            Push::State(state) => {
                self.lecture.state = state;
                if state == LectureState::Cancelled {
                    return Err(CLOSE_CANCELLED);
                }
                return Ok(vec![ChatServerMessage::State { state }]);
            }
            Push::Event(event) => event,
        };
        let message = match &*event {
            BusEvent::Message { message, .. } => ChatServerMessage::Message {
                message: message.clone(),
            },
            BusEvent::Deleted { message_id, .. } => ChatServerMessage::Deleted {
                message_id: *message_id,
            },
            BusEvent::Pinned { message, .. } => ChatServerMessage::Pinned {
                message: message.clone(),
            },
            BusEvent::Question {
                question,
                previous,
                voter,
                ..
            } => {
                return Ok(self
                    .question(question, *previous, *voter)
                    .into_iter()
                    .collect());
            }
            BusEvent::Muted { user, until, .. } if Some(*user) == self.user() => {
                ChatServerMessage::Muted {
                    until: until.clone(),
                }
            }
            BusEvent::Muted { .. } | BusEvent::State { .. } => return Ok(Vec::new()),
        };
        Ok(vec![message])
    }

    /// A question as this receiver sees it, or its removal.
    fn question(
        &mut self,
        question: &ChatQuestion,
        previous: Option<QuestionStatus>,
        voter: Option<Uuid>,
    ) -> Option<ChatServerMessage> {
        let me = self.user();
        if voter.is_some() && voter == me {
            if question.voted {
                self.voted.insert(question.id);
            } else {
                self.voted.remove(&question.id);
            }
        }
        if sees(question, question.status, me, self.moderator) {
            let mut question = question.clone();
            question.voted = self.voted.contains(&question.id);
            return Some(ChatServerMessage::Question { question });
        }
        let was_seen = previous.is_some_and(|p| sees(question, p, me, self.moderator));
        was_seen.then_some(ChatServerMessage::QuestionRemoved {
            question_id: question.id,
        })
    }

    /// Handles one frame from the browser.
    async fn client(&mut self, body: &str) -> Reply {
        let Ok(message) = serde_json::from_str::<ChatClientMessage>(body) else {
            return Ok(Some(error(ChatErrorCode::BadMessage, None)));
        };
        match message {
            ChatClientMessage::Ping => Ok(Some(ChatServerMessage::Pong)),
            ChatClientMessage::Send { client_id, text } => self.post(client_id, text, false).await,
            ChatClientMessage::Ask { client_id, text } => self.post(client_id, text, true).await,
            ChatClientMessage::Vote { question_id } => self.vote(question_id).await,
        }
    }

    /// Who may post now: signed in, on air, still allowed in.
    async fn poster(
        &self,
        client_id: Option<&str>,
    ) -> Result<Result<ChatAuthor, ChatServerMessage>, u16> {
        let refuse = |code| Ok(Err(error(code, client_id.map(str::to_owned))));
        let Some(author) = self.author.clone() else {
            return refuse(ChatErrorCode::NotAllowed);
        };
        if self.lecture.state != LectureState::Live {
            return refuse(ChatErrorCode::NotAllowed);
        }
        let allowed = Self::allowed(&self.state, &self.lecture, Some(author.id), self.moderator)
            .await
            .map_err(|e| internal(&e))?;
        if !allowed {
            return Err(CLOSE_NO_ACCESS);
        }
        Ok(Ok(author))
    }

    async fn post(&mut self, client_id: String, body: String, question: bool) -> Reply {
        if client_id.is_empty() || client_id.chars().count() > 64 {
            return Ok(Some(error(ChatErrorCode::BadMessage, None)));
        }
        let author = match self.poster(Some(&client_id)).await? {
            Ok(author) => author,
            Err(refused) => return Ok(Some(refused)),
        };
        let refuse = |code| Ok(Some(error(code, Some(client_id.clone()))));
        let Some(body) = clean(&body, if question { 300 } else { 500 }) else {
            return refuse(ChatErrorCode::InvalidText);
        };
        let db = &self.state.db;
        let id = self.lecture.id;
        if db
            .muted(id, author.id)
            .await
            .map_err(|e| internal(&e))?
            .is_some()
        {
            return refuse(ChatErrorCode::Muted);
        }
        let limit = if question { Limit::Ask } else { Limit::Send };
        let wait = self
            .state
            .chat
            .limit(limit, author.id)
            .await
            .map_err(|e| internal(&e))?;
        if let Some(wait) = wait {
            return Ok(Some(ChatServerMessage::Error {
                code: ChatErrorCode::RateLimited,
                client_id: Some(client_id),
                retry_after_ms: Some(wait),
            }));
        }
        let (stored, event) = if question {
            let status = if self.lecture.moderate_questions && !self.moderator {
                QuestionStatus::Pending
            } else {
                QuestionStatus::Approved
            };
            let asked = db
                .ask(id, &author, body, status)
                .await
                .map_err(|e| internal(&e))?;
            let event = BusEvent::Question {
                lecture: id,
                question: asked.clone(),
                previous: None,
                voter: None,
            };
            (asked.id, event)
        } else {
            let message = db
                .post_message(id, &author, body)
                .await
                .map_err(|e| internal(&e))?;
            (
                message.id,
                BusEvent::Message {
                    lecture: id,
                    message,
                },
            )
        };
        self.state.chat.announce(event).await;
        Ok(Some(ChatServerMessage::Ack {
            client_id,
            id: stored,
        }))
    }

    async fn vote(&mut self, question: Uuid) -> Reply {
        let author = match self.poster(None).await? {
            Ok(author) => author,
            Err(refused) => return Ok(Some(refused)),
        };
        let db = &self.state.db;
        let id = self.lecture.id;
        let found = db
            .question(id, question, Some(author.id))
            .await
            .map_err(|e| internal(&e))?;
        let Some(found) = found.filter(|q| sees(q, q.status, Some(author.id), self.moderator))
        else {
            return Ok(Some(error(ChatErrorCode::NotFound, None)));
        };
        let changed = db
            .toggle_vote(id, question, author.id)
            .await
            .map_err(|e| internal(&e))?;
        if let Some(changed) = changed {
            self.state
                .chat
                .announce(BusEvent::Question {
                    lecture: id,
                    question: changed,
                    previous: Some(found.status),
                    voter: Some(author.id),
                })
                .await;
        }
        Ok(None)
    }
}
