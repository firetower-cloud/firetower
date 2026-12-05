//! An SMTP server, in this process, that keeps what it was given.
//!
//! **The assertion is on the message that would actually have been
//! delivered.** A mock at the call site asserts that `send` was called with
//! the arguments the test passed it, which is a tautology: it cannot catch a
//! From address that `lettre` rejects, an envelope recipient that does not
//! match the header, a body that was never encoded, or a link built from the
//! wrong origin. This speaks enough of RFC 5321 for `lettre` to complete a
//! session against it, and hands the test the bytes that came down the wire.
//!
//! Plain SMTP only, so tests configure [`super::Security::None`]. Doing
//! STARTTLS here would mean a certificate authority, a leaf for `127.0.0.1`
//! and a trust store in the test process — which would test rustls rather than
//! this product.

use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

/// One message, as the server received it.
#[derive(Debug, Clone)]
pub struct Delivered {
    /// The envelope sender, inside the angle brackets.
    pub mail_from: String,
    /// Every envelope recipient, in order.
    pub rcpt_to: Vec<String>,
    /// Headers and body, as sent, with the dot-stuffing undone.
    pub data: String,
    /// The argument to `AUTH`, when the client sent one. Base64, as the wire
    /// carries it — a test asserts that a credential was offered, not what it
    /// was.
    pub authenticated: bool,
}

impl Delivered {
    /// Whether a string appears anywhere in the delivered message.
    pub fn carries(&self, what: &str) -> bool {
        self.data.contains(what)
    }

    /// The message as the person reading it sees it: everything after the
    /// blank line that ends the headers.
    ///
    /// The other half of [`header`], and worth having separately: `carries`
    /// searches the headers too, so a check that a string is in the *body*
    /// can be satisfied by a subject line that happens to contain it.
    ///
    /// [`header`]: Delivered::header
    pub fn body(&self) -> String {
        self.data
            .lines()
            .skip_while(|l| !l.trim().is_empty())
            .skip(1)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// One header's value, unfolded enough for a subject line.
    pub fn header(&self, name: &str) -> Option<String> {
        let prefix = format!("{name}: ");
        self.data
            .lines()
            .take_while(|l| !l.trim().is_empty())
            .find(|l| {
                l.to_ascii_lowercase()
                    .starts_with(&prefix.to_ascii_lowercase())
            })
            .map(|l| l[prefix.len()..].trim().to_string())
    }
}

/// What this sink answers `AUTH` with.
enum Answer {
    Accept,
    /// A refusal, verbatim, including its code. The product has to report it
    /// unchanged, so the test supplies the exact line a real relay sends.
    Refuse(String),
}

pub struct Sink {
    pub port: u16,
    delivered: Arc<Mutex<Vec<Delivered>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Sink {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Sink {
    /// A relay that takes everything.
    pub async fn open() -> Self {
        Self::serving(Answer::Accept).await
    }

    /// A relay that refuses the credential, in its own words.
    pub async fn refusing(response: &str) -> Self {
        Self::serving(Answer::Refuse(response.to_string())).await
    }

    async fn serving(answer: Answer) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let delivered: Arc<Mutex<Vec<Delivered>>> = Default::default();
        let kept = delivered.clone();
        let answer = Arc::new(answer);
        let task = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    return;
                };
                let kept = kept.clone();
                let answer = answer.clone();
                // One task per connection, so a client that opens a second
                // one — which `lettre`'s pool does — is not held behind the
                // first.
                tokio::spawn(async move {
                    let _ = session(socket, &answer, &kept).await;
                });
            }
        });
        Self {
            port,
            delivered,
            task,
        }
    }

    /// Everything handed over so far.
    pub fn delivered(&self) -> Vec<Delivered> {
        self.delivered.lock().unwrap().clone()
    }

    /// The one message handed over, or a failure naming how many there were.
    pub fn only(&self) -> Delivered {
        let all = self.delivered();
        assert_eq!(all.len(), 1, "expected one message, got {}", all.len());
        all.into_iter().next().unwrap()
    }
}

async fn session(
    socket: tokio::net::TcpStream,
    answer: &Answer,
    kept: &Arc<Mutex<Vec<Delivered>>>,
) -> std::io::Result<()> {
    let (read, mut write) = socket.into_split();
    let mut read = BufReader::new(read);
    let mut line = String::new();

    write.write_all(b"220 sink.test ESMTP ready\r\n").await?;

    let mut mail_from = String::new();
    let mut rcpt_to: Vec<String> = Vec::new();
    let mut authenticated = false;

    loop {
        line.clear();
        if read.read_line(&mut line).await? == 0 {
            return Ok(());
        }
        let command = line.trim_end_matches(['\r', '\n']);
        let word = command
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();

        match word.as_str() {
            "EHLO" => {
                // `AUTH PLAIN LOGIN` so a client with a credential offers it,
                // and `8BITMIME` so a body is not quoted-printable-encoded
                // where it does not have to be.
                write
                    .write_all(b"250-sink.test\r\n250-AUTH PLAIN LOGIN\r\n250 8BITMIME\r\n")
                    .await?;
            }
            "HELO" => write.write_all(b"250 sink.test\r\n").await?,
            "AUTH" => match answer {
                Answer::Accept => {
                    authenticated = true;
                    write
                        .write_all(b"235 2.7.0 Authentication successful\r\n")
                        .await?;
                }
                Answer::Refuse(said) => {
                    write.write_all(format!("{said}\r\n").as_bytes()).await?;
                }
            },
            "MAIL" => {
                mail_from = inside_brackets(command);
                write.write_all(b"250 2.1.0 Ok\r\n").await?;
            }
            "RCPT" => {
                rcpt_to.push(inside_brackets(command));
                write.write_all(b"250 2.1.5 Ok\r\n").await?;
            }
            "DATA" => {
                write
                    .write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n")
                    .await?;
                let mut data = String::new();
                loop {
                    line.clear();
                    if read.read_line(&mut line).await? == 0 {
                        return Ok(());
                    }
                    let body = line.trim_end_matches(['\r', '\n']);
                    if body == "." {
                        break;
                    }
                    // RFC 5321 §4.5.2: a line that began with a dot was sent
                    // with a second one in front of it.
                    data.push_str(body.strip_prefix("..").unwrap_or(body));
                    data.push('\n');
                }
                kept.lock().unwrap().push(Delivered {
                    mail_from: std::mem::take(&mut mail_from),
                    rcpt_to: std::mem::take(&mut rcpt_to),
                    data,
                    authenticated,
                });
                write.write_all(b"250 2.0.0 Ok: queued\r\n").await?;
            }
            "RSET" => write.write_all(b"250 2.0.0 Ok\r\n").await?,
            "NOOP" => write.write_all(b"250 2.0.0 Ok\r\n").await?,
            "QUIT" => {
                write.write_all(b"221 2.0.0 Bye\r\n").await?;
                return Ok(());
            }
            _ => {
                write
                    .write_all(b"502 5.5.2 Command not implemented\r\n")
                    .await?;
            }
        }
    }
}

/// `MAIL FROM:<a@b>` and `RCPT TO:<a@b>` both carry one address in brackets.
fn inside_brackets(command: &str) -> String {
    command
        .split_once('<')
        .and_then(|(_, rest)| rest.split_once('>'))
        .map(|(address, _)| address.to_string())
        .unwrap_or_default()
}
