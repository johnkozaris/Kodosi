//! The voice at Soniox.

use super::{Orders, Playing, Say};
use crate::speech::{self, Client, Synthesis};

pub(super) async fn generate(client: &Client, orders: &Orders) -> crate::Result<()> {
    let cloud = orders.cloud.as_ref().ok_or(crate::Error::Stopped)?;
    let mut stopped = orders.wave.subscribe();
    let mut socket = tokio::select! {
        biased;
        _ = stopped.changed() => None,
        connected = Synthesis::connect(client) => connected.ok(),
    };
    loop {
        let (order, closed) = {
            let mut queue = orders.lock();
            (queue.next(), queue.closed)
        };
        if closed {
            break;
        }
        let Some(order) = order else {
            let lost = async {
                match &mut socket {
                    Some(voice) => while voice.idle().await {},
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = cloud.ready.notified() => {}
                () = lost => socket = None,
            }
            continue;
        };
        stopped.mark_unchanged();
        let mut playing = Playing::new(orders, &order);
        if !playing.current() {
            continue;
        }
        let (text, language, emotion) = match &order.say {
            Say::Words {
                text,
                language,
                emotion,
            } => (text, language.as_deref().unwrap_or("en"), *emotion),
            Say::Sound(samples) => {
                playing.part(samples, String::new());
                playing.end(false);
                continue;
            }
        };
        let saying = async {
            if socket.is_none() {
                socket = Some(Synthesis::connect(client).await?);
            }
            let voice = socket.as_mut().ok_or(crate::Error::Stopped)?;
            speech::speak(voice, text, language, true, emotion, |audio, words| {
                let samples = audio
                    .chunks_exact(2)
                    .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.)
                    .collect::<Vec<_>>();
                playing.part(&samples, words);
                Ok(())
            })
            .await
        };
        let said = tokio::select! {
            biased;
            _ = stopped.changed() => None,
            said = saying => Some(said),
        };
        match said {
            Some(Ok(())) => playing.end(false),
            Some(Err(error)) => {
                let lost = socket.as_ref().is_some_and(Synthesis::disconnected);
                if playing.wave.is_none() || !lost {
                    return Err(error);
                }
                socket = None;
                playing.end(true);
            }
            None => {
                if let Some(voice) = &mut socket
                    && voice.cancel().await.is_err()
                {
                    socket = None;
                }
            }
        }
    }
    if let Some(voice) = &mut socket {
        voice.close().await;
    }
    Ok(())
}
