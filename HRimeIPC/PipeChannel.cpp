#include "stdafx.h"

#include <PipeChannel.h>

using namespace hrime;
using namespace std;
using namespace boost;

#define _ThrowLastError throw ::GetLastError()
#define _ThrowCode(__c) throw __c
#define _ThrowIfNot(__c)                 \
  {                                      \
    DWORD err;                           \
    if ((err = ::GetLastError()) != __c) \
      throw err;                         \
  }

PipeChannelBase::PipeChannelBase(std::wstring&& pn_cmd,
                                 size_t bs = 4 * 1024,
                                 SECURITY_ATTRIBUTES* s = NULL,
                                 DWORD io_timeout_ms = 0)
    : pname(pn_cmd), buff_size(bs), io_timeout_ms_(io_timeout_ms), sa(s) {};

PipeChannelBase::~PipeChannelBase() {
  // Thread-specific pointers are cleaned up automatically
}

bool PipeChannelBase::_Ensure() {
  try {
    HANDLE* phandle = _GetPipeHandle();
    if (_Invalid(*phandle)) {
      *phandle = _Connect(pname.c_str());
      return !_Invalid(*phandle);
    }
  } catch (...) {
    return false;
  }

  return true;
}

HANDLE PipeChannelBase::_Connect(const wchar_t* name) {
  HANDLE pipe = INVALID_HANDLE_VALUE;
  DWORD waited = 0;
  while (_Invalid(pipe = _TryConnect())) {
    if (waited >= kClientConnectTimeoutMs) {
      // All pipe instances are busy and the server is not accepting new
      // connections. Give up instead of blocking the caller (a TSF
      // callback on a UI thread) forever.
      _ThrowCode(ERROR_PIPE_BUSY);
    }
    // 轮询间隔调短：服务端每次只放一个管道实例，多个进程同时激活 TSF 时
    // 每 500ms 才看一眼会白等最多半秒；50ms 粒度仍受 1s 总超时约束。
    ::WaitNamedPipe(name, 50);
    waited += 50;
  }
  DWORD mode = PIPE_READMODE_MESSAGE;
  if (!SetNamedPipeHandleState(pipe, &mode, NULL, NULL)) {
    _ThrowLastError;
  }
  return pipe;
}

void PipeChannelBase::_Reconnect() {
  HANDLE* phandle = _GetPipeHandle();
  _FinalizePipe(*phandle);
  _Ensure();
}

HANDLE PipeChannelBase::_TryConnect() {
  // FILE_FLAG_OVERLAPPED lets the client bound every wait on this handle
  // (see _WritePipe / _ReceiveWithTimeout).
  auto pipe = ::CreateFile(pname.c_str(), GENERIC_READ | GENERIC_WRITE, 0, NULL,
                           OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
  if (!_Invalid(pipe)) {
    // connected to the pipe
    return pipe;
  }
  // being busy is not really an error since we just need to wait.
  _ThrowIfNot(ERROR_PIPE_BUSY);
  // All pipe instances are busy
  return INVALID_HANDLE_VALUE;
}

size_t PipeChannelBase::_WritePipe(HANDLE pipe,
                                   size_t s,
                                   char* b,
                                   DWORD timeoutMs) {
  DWORD lwritten;
  if (timeoutMs == 0) {
    if (!::WriteFile(pipe, b, s, &lwritten, NULL) || lwritten <= 0) {
      _ThrowLastError;
    }
    ::FlushFileBuffers(pipe);
    return lwritten;
  }
  // Bounded write: a full pipe buffer must never block a UI thread forever.
  HANDLE hEvent = ::CreateEventW(NULL, TRUE, FALSE, NULL);
  if (!hEvent) {
    _ThrowLastError;
  }
  OVERLAPPED ov{};
  ov.hEvent = hEvent;
  BOOL success = ::WriteFile(pipe, b, static_cast<DWORD>(s), &lwritten, &ov);
  if (!success && ::GetLastError() == ERROR_IO_PENDING) {
    if (::WaitForSingleObject(hEvent, timeoutMs) == WAIT_TIMEOUT) {
      ::CancelIoEx(pipe, &ov);
      ::WaitForSingleObject(hEvent, 1000);
      ::CloseHandle(hEvent);
      HANDLE* phandle = _GetPipeHandle();
      _FinalizePipe(*phandle);
      _ThrowCode(ERROR_TIMEOUT);
    }
    success = ::GetOverlappedResult(pipe, &ov, &lwritten, FALSE);
  }
  ::CloseHandle(hEvent);
  if (!success || lwritten <= 0) {
    _ThrowLastError;
  }
  ::FlushFileBuffers(pipe);
  return lwritten;
}

void PipeChannelBase::_FinalizePipe(HANDLE& p) {
  if (!_Invalid(p)) {
    DisconnectNamedPipe(p);
    CloseHandle(p);
  }
  p = INVALID_HANDLE_VALUE;
}

void PipeChannelBase::_Receive(HANDLE pipe, LPVOID msg, size_t rec_len) {
  DWORD lread;
  BOOL success = ::ReadFile(pipe, msg, rec_len, &lread, NULL);
  if (!success) {
    _ThrowIfNot(ERROR_MORE_DATA);

    auto ctx = _GetContext();
    memset(ctx->buffer.get(), 0, buff_size);
    success = ::ReadFile(pipe, ctx->buffer.get(), buff_size, &lread, NULL);
    if (!success) {
      _ThrowLastError;
    }
  }
  _GetContext()->has_body = false;
}

void PipeChannelBase::_ReceiveWithTimeout(HANDLE pipe,
                                          LPVOID msg,
                                          size_t rec_len,
                                          DWORD timeoutMs) {
  HANDLE hEvent = ::CreateEventW(NULL, TRUE, FALSE, NULL);
  if (!hEvent) {
    _ThrowLastError;
  }
  OVERLAPPED ov{};
  ov.hEvent = hEvent;
  DWORD lread = 0;
  BOOL success =
      ::ReadFile(pipe, msg, static_cast<DWORD>(rec_len), &lread, &ov);
  if (!success && ::GetLastError() == ERROR_IO_PENDING) {
    if (::WaitForSingleObject(hEvent, timeoutMs) == WAIT_TIMEOUT) {
      // Server is not responding. Cancel the read, drop the connection and
      // report failure so the caller degrades instead of freezing.
      ::CancelIoEx(pipe, &ov);
      ::WaitForSingleObject(hEvent, 1000);
      ::CloseHandle(hEvent);
      HANDLE* phandle = _GetPipeHandle();
      _FinalizePipe(*phandle);
      _ThrowCode(ERROR_TIMEOUT);
    }
    success = ::GetOverlappedResult(pipe, &ov, &lread, FALSE);
  }
  if (!success && ::GetLastError() == ERROR_MORE_DATA) {
    // Response larger than the result struct: read the remainder into the
    // channel buffer, same as the synchronous path.
    auto ctx = _GetContext();
    memset(ctx->buffer.get(), 0, buff_size);
    success = ::ReadFile(pipe, ctx->buffer.get(), static_cast<DWORD>(buff_size),
                         &lread, NULL);
    if (!success) {
      ::CloseHandle(hEvent);
      _ThrowLastError;
    }
  } else if (!success) {
    ::CloseHandle(hEvent);
    _ThrowLastError;
  }
  ::CloseHandle(hEvent);
  _GetContext()->has_body = false;
}

HANDLE PipeChannelBase::_ConnectServerPipe(std::wstring& pn) {
  HANDLE pipe =
      CreateNamedPipe(pn.c_str(), PIPE_ACCESS_DUPLEX,
                      PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT,
                      PIPE_UNLIMITED_INSTANCES, buff_size, buff_size, 0, sa);
  if (pipe == INVALID_HANDLE_VALUE || !::ConnectNamedPipe(pipe, NULL)) {
    _ThrowLastError;
  }
  return pipe;
}
