use super::*;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

enum Event {
    Sent,
    Headers,
    Read(u32),
    Error(u32),
    Closing,
}

pub(super) struct AsyncRequest {
    request: Option<Request>,
    events: Receiver<Event>,
    context: usize,
    buffer: Box<[u8; 64 * 1024]>,
}

unsafe extern "system" fn callback(
    _: *mut c_void,
    context: usize,
    status: u32,
    info: *mut c_void,
    length: u32,
) {
    if context == 0 {
        return;
    }
    if status == WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
        let sender = unsafe { Box::from_raw(context as *mut Sender<Event>) };
        let _ = sender.send(Event::Closing);
        return;
    }
    let event = match status {
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE => Event::Sent,
        WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => Event::Headers,
        WINHTTP_CALLBACK_STATUS_READ_COMPLETE => Event::Read(length),
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR if !info.is_null() => {
            Event::Error(unsafe { (*(info as *const WINHTTP_ASYNC_RESULT)).dwError })
        }
        _ => return,
    };
    let sender = unsafe { &*(context as *const Sender<Event>) };
    let _ = sender.send(event);
}

impl AsyncRequest {
    pub fn new(request: Request) -> AppResult<Self> {
        let (sender, events) = mpsc::channel();
        let context = Box::into_raw(Box::new(sender)) as usize;
        let set = checked(unsafe {
            WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_CONTEXT_VALUE,
                (&raw const context).cast(),
                size_of::<usize>() as u32,
            )
        });
        if let Err(error) = set {
            unsafe {
                drop(Box::from_raw(context as *mut Sender<Event>));
            }
            return Err(error);
        }
        let flags = WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
            | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE
            | WINHTTP_CALLBACK_STATUS_READ_COMPLETE
            | WINHTTP_CALLBACK_STATUS_REQUEST_ERROR
            | WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING;
        let previous = unsafe { WinHttpSetStatusCallback(request.0, Some(callback), flags, 0) };
        if previous.is_some_and(|function| function as usize == usize::MAX) {
            unsafe {
                drop(Box::from_raw(context as *mut Sender<Event>));
            }
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(Self {
            request: Some(request),
            events,
            context,
            buffer: Box::new([0; 64 * 1024]),
        })
    }
    pub fn handle(&self) -> *mut c_void {
        self.request.as_ref().unwrap().0
    }
    fn wait(&self, control: &Control) -> AppResult<Event> {
        loop {
            control.check()?;
            match self.events.recv_timeout(Duration::from_millis(25)) {
                Ok(Event::Error(code)) => {
                    return Err(std::io::Error::from_raw_os_error(code as i32).into());
                }
                Ok(event) => {
                    control.check()?;
                    return Ok(event);
                }
                Err(RecvTimeoutError::Timeout) => (),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("다운로드 알림이 중단됐습니다.".into());
                }
            }
        }
    }
    pub fn send(&self, control: &Control) -> AppResult<()> {
        control.check()?;
        checked(unsafe {
            WinHttpSendRequest(self.handle(), null(), 0, null(), 0, 0, self.context)
        })?;
        if !matches!(self.wait(control)?, Event::Sent) {
            return Err("다운로드 요청 상태가 올바르지 않습니다.".into());
        }
        checked(unsafe { WinHttpReceiveResponse(self.handle(), null_mut()) })?;
        if !matches!(self.wait(control)?, Event::Headers) {
            return Err("다운로드 응답 상태가 올바르지 않습니다.".into());
        }
        Ok(())
    }
    pub fn read(&mut self, control: &Control) -> AppResult<&[u8]> {
        control.check()?;
        checked(unsafe {
            WinHttpReadData(
                self.handle(),
                self.buffer.as_mut_ptr().cast(),
                self.buffer.len() as u32,
                null_mut(),
            )
        })?;
        let Event::Read(length) = self.wait(control)? else {
            return Err("다운로드 읽기 상태가 올바르지 않습니다.".into());
        };
        Ok(&self.buffer[..length as usize])
    }
}

impl Drop for AsyncRequest {
    fn drop(&mut self) {
        drop(self.request.take());
        while let Ok(event) = self.events.recv() {
            if matches!(event, Event::Closing) {
                break;
            }
        }
    }
}
