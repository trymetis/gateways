use std::cell::Cell;
use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::Bytes;
use futures_util::{Stream, stream};
use metis_gateway_macros::DebugCustom;
use worker::js_sys::{Function, Object, Promise, Reflect, Uint8Array};
use worker::send::{SendFuture, SendWrapper};
use worker::wasm_bindgen::{JsCast, JsValue};
use worker::wasm_bindgen_futures::JsFuture;
use worker::web_sys::ReadableStream;

const LARGEST_CHUNK: u32 = 1024 * 1024;

type Reads = Pin<Box<dyn Stream<Item = Result<Bytes, worker::Error>>>>;

#[derive(DebugCustom)]
#[debug(name_only)]
pub struct Chunks(SendWrapper<Reads>);

struct Reader {
    reader: JsValue,
    ended: Cell<bool>,
}

impl Reader {
    fn of(stream: &ReadableStream) -> Result<Self, JsValue> {
        let options = Object::new();
        Reflect::set(&options, &"mode".into(), &"byob".into())?;
        let get: Function = Reflect::get(stream, &"getReader".into())?.dyn_into()?;
        Ok(Self {
            reader: get.call1(stream, &options)?,
            ended: Cell::new(false),
        })
    }

    fn read(
        &self,
        buffer: Uint8Array,
    ) -> SendFuture<impl Future<Output = Result<Option<Uint8Array>, JsValue>>> {
        SendFuture::new(async move {
            self.ended.set(true);
            let read: Function = Reflect::get(&self.reader, &"readAtLeast".into())?.dyn_into()?;
            let answer: Promise = read
                .call2(&self.reader, &buffer.length().into(), &buffer)?
                .dyn_into()?;
            let value = Reflect::get(&JsFuture::from(answer).await?, &"value".into())?;
            let filled = value
                .dyn_into::<Uint8Array>()
                .ok()
                .filter(|filled| filled.length() > 0);
            self.ended.set(filled.is_none());
            Ok(filled)
        })
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if !self.ended.get()
            && let Ok(cancel) = Reflect::get(&self.reader, &"cancel".into())
            && let Ok(cancel) = cancel.dyn_into::<Function>()
        {
            let _ = cancel.call0(&self.reader);
        }
    }
}

impl Chunks {
    // NOTE: a plain read answers 4 KiB, so a large file would spend a Worker's CPU time on reads.
    pub fn of(stream: &ReadableStream, size: Option<u64>) -> Result<Self, worker::Error> {
        let reader = Reader::of(stream)?;
        let whole = size.and_then(|size| u32::try_from(size).ok());
        let buffer = Uint8Array::new_with_length(
            whole.map_or(LARGEST_CHUNK, |whole| whole.clamp(1, LARGEST_CHUNK)),
        );
        let chunks = stream::try_unfold((reader, buffer), |(reader, buffer)| async move {
            let read = reader.read(buffer).await?;
            Ok(read.map(|read| {
                let chunk = Bytes::from(read.to_vec());
                (chunk, (reader, Uint8Array::new(&read.buffer())))
            }))
        });
        Ok(Self(SendWrapper(Box::pin(chunks))))
    }
}

impl Stream for Chunks {
    type Item = Result<Bytes, worker::Error>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.0.as_mut().poll_next(context)
    }
}
