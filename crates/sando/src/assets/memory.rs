//! An asset the program carries, as a file for tower-http to serve, so that
//! types, ranges and conditional requests are answered as for one on disk.

use std::future::{Ready, ready};
use std::io::{Cursor, Error, ErrorKind, Result, SeekFrom};
use std::path::PathBuf;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::SystemTime;

use tokio::io::{AsyncRead, AsyncSeek, ReadBuf};
use tower_http::services::ServeDir;
use tower_http::services::fs::{Backend, DefaultServeDirFallback, File, Metadata};

/// A service that answers any path with `bytes`, typed by the path's
/// extension.
pub fn file(bytes: &'static [u8]) -> ServeDir<DefaultServeDirFallback, Memory> {
    ServeDir::with_backend("", Memory(bytes))
}

#[derive(Debug, Clone, Copy)]
pub struct Memory(&'static [u8]);

impl Backend for Memory {
    type File = Open;
    type Metadata = Size;
    type OpenFuture = Ready<Result<Open>>;
    type MetadataFuture = Ready<Result<Size>>;

    fn open(&self, _: PathBuf) -> Self::OpenFuture {
        ready(Ok(Open(Cursor::new(self.0))))
    }

    fn metadata(&self, _: PathBuf) -> Self::MetadataFuture {
        ready(Ok(Size(self.0.len())))
    }
}

pub struct Open(Cursor<&'static [u8]>);

impl File for Open {
    type Metadata = Size;
    type MetadataFuture<'a> = Ready<Result<Size>>;

    fn metadata(&self) -> Self::MetadataFuture<'_> {
        ready(Ok(Size(self.0.get_ref().len())))
    }
}

impl AsyncRead for Open {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl AsyncSeek for Open {
    fn start_seek(mut self: Pin<&mut Self>, position: SeekFrom) -> Result<()> {
        Pin::new(&mut self.0).start_seek(position)
    }

    fn poll_complete(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<u64>> {
        Pin::new(&mut self.0).poll_complete(cx)
    }
}

pub struct Size(usize);

impl Metadata for Size {
    fn is_dir(&self) -> bool {
        false
    }

    /// The program does not know, so no answer says.
    fn modified(&self) -> Result<SystemTime> {
        Err(Error::from(ErrorKind::Unsupported))
    }

    fn len(&self) -> u64 {
        self.0 as u64
    }
}
