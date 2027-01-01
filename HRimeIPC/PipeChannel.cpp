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
    }
    last_connect_error_ = 0;
    return !_Invalid(*phandle);
  } catch (DWORD err) {
    last_connect_error_ = err ? err : ERROR_OPEN_FAILED;
  } catch (...) {
    last_connect_error_ = ::GetLastError();
  }
  if (last_connect_error_ == 0)
    last_connect_error_ = ERROR_OPEN_FAILED;
  return false;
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

namespace {

// 在 OVERLAPPED 管道句柄上完成一次读：阻塞到读完、超时取消或抛 DWORD 错误。
// `more_data` 仅在管道消息大于本次缓冲时置 TRUE。
DWORD ReadPipeOnce(HANDLE pipe,
                   LPVOID buf,
                   DWORD size,
                   DWORD timeoutMs,
                   BOOL* more_data) {
  *more_data = FALSE;
  HANDLE hEvent = ::CreateEventW(NULL, TRUE, FALSE, NULL);
  if (!hEvent)
    throw static_cast<DWORD>(::GetLastError());
  OVERLAPPED ov{};
  ov.hEvent = hEvent;
  // OVERLAPPED 句柄上系统不会回填 lpNumberOfBytesRead，必须传 NULL 并用
  // GetOverlappedResult 取真实字节数，否则同步读返回 TRUE 时字节数仍是 0。
  BOOL ok = ::ReadFile(pipe, buf, size, NULL, &ov);
  DWORD err = ok ? ERROR_SUCCESS : ::GetLastError();
  if (!ok && err == ERROR_IO_PENDING) {
    DWORD wait_ms = (timeoutMs == 0) ? INFINITE : timeoutMs;
    if (::WaitForSingleObject(hEvent, wait_ms) != WAIT_OBJECT_0) {
      ::CancelIoEx(pipe, &ov);
      ::WaitForSingleObject(hEvent, 1000);
      ::CloseHandle(hEvent);
      throw static_cast<DWORD>(ERROR_TIMEOUT);
    }
  }
  DWORD transferred = 0;
  BOOL got = ::GetOverlappedResult(pipe, &ov, &transferred, FALSE);
  err = got ? ERROR_SUCCESS : ::GetLastError();
  ::CloseHandle(hEvent);
  if (!got) {
    if (err == ERROR_MORE_DATA) {
      *more_data = TRUE;
      return transferred;
    }
    throw err ? err : static_cast<DWORD>(ERROR_READ_FAULT);
  }
  (void)ok;
  return transferred;
}

}  // namespace

size_t PipeChannelBase::_WritePipe(HANDLE pipe,
                                   size_t s,
                                   char* b,
                                   DWORD timeoutMs) {
  if (timeoutMs == 0) {
    // 服务端同步句柄：不带 OVERLAPPED 直接写。
    size_t total = 0;
    while (total < s) {
      DWORD written = 0;
      if (!::WriteFile(pipe, b + total, static_cast<DWORD>(s - total),
                       &written, NULL) ||
          written == 0) {
        _ThrowLastError;
      }
      total += written;
    }
    ::FlushFileBuffers(pipe);
    return total;
  }

  size_t written_total = 0;
  while (written_total < s) {
    HANDLE hEvent = ::CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!hEvent)
      _ThrowLastError;
    OVERLAPPED ov{};
    ov.hEvent = hEvent;
    // 同样通过 GetOverlappedResult 取字节数，避免同步写成功但 lwritten 为 0 误判。
    BOOL success = ::WriteFile(pipe, b + written_total,
                               static_cast<DWORD>(s - written_total), NULL,
                               &ov);
    DWORD err = success ? ERROR_SUCCESS : ::GetLastError();
    if (!success && err == ERROR_IO_PENDING) {
      DWORD wait_ms = (timeoutMs == 0) ? INFINITE : timeoutMs;
      if (::WaitForSingleObject(hEvent, wait_ms) != WAIT_OBJECT_0) {
        ::CancelIoEx(pipe, &ov);
        ::WaitForSingleObject(hEvent, 1000);
        ::CloseHandle(hEvent);
        _ThrowCode(ERROR_TIMEOUT);
      }
    }
    DWORD lwritten = 0;
    success = ::GetOverlappedResult(pipe, &ov, &lwritten, FALSE);
    err = success ? ERROR_SUCCESS : ::GetLastError();
    ::CloseHandle(hEvent);
    if (!success || lwritten == 0)
      throw (err ? err : static_cast<DWORD>(ERROR_WRITE_FAULT));
    written_total += lwritten;
  }
  return written_total;
}

void PipeChannelBase::_FinalizePipe(HANDLE& p) {
  if (!_Invalid(p) && p != NULL) {
    CancelIoEx(p, NULL);
    CloseHandle(p);
  }
  p = INVALID_HANDLE_VALUE;
}

void PipeChannelBase::_Receive(HANDLE pipe, LPVOID msg, size_t rec_len) {
  auto ctx = _GetContext();
  ctx->response_body_bytes = 0;
  DWORD lread = 0;
  BOOL success = ::ReadFile(pipe, msg, static_cast<DWORD>(rec_len), &lread, NULL);
  if (!success) {
    _ThrowIfNot(ERROR_MORE_DATA);
    // 前 rec_len 字节已读进 msg，剩余正文接着放在 rec_len 之后（与 ReceiveBuffer 对应）。
    size_t offset = 0;
    for (;;) {
      size_t pos = rec_len + offset;
      if (pos + 65536 + sizeof(wchar_t) > ctx->buffer.size())
        ctx->buffer.resize(pos + 65536 + sizeof(wchar_t), 0);
      DWORD got = 0;
      BOOL ok = ::ReadFile(pipe, ctx->buffer.data() + pos, 65536, &got, NULL);
      offset += got;
      if (!ok) {
        if (::GetLastError() != ERROR_MORE_DATA)
          _ThrowLastError;
        if (offset > 4 * 1024 * 1024)
          throw static_cast<DWORD>(ERROR_BUFFER_OVERFLOW);
        continue;
      }
      break;
    }
    ctx->response_body_bytes = offset;
  }
  ctx->has_body = false;
}

void PipeChannelBase::_ReceiveWithTimeout(HANDLE pipe,
                                          LPVOID msg,
                                          size_t rec_len,
                                          DWORD timeoutMs) {
  auto ctx = _GetContext();
  ctx->response_body_bytes = 0;
  if (rec_len > ctx->buffer.size())
    ctx->buffer.resize(rec_len, 0);

  DWORD deadline_tick = ::GetTickCount();
  BOOL more_data = FALSE;
  DWORD got = ReadPipeOnce(pipe, msg, static_cast<DWORD>(rec_len), timeoutMs,
                           &more_data);
  (void)got;
  if (more_data) {
    // 正文从 _ResSize 之后连续存放，直到读完本消息全部剩余分片。
    size_t offset = 0;
    const size_t max_body = 4 * 1024 * 1024;
    for (;;) {
      if (ctx->buffer.size() < rec_len + offset + 65536 + sizeof(wchar_t))
        ctx->buffer.resize(rec_len + offset + 65536 + sizeof(wchar_t), 0);
      size_t room = ctx->buffer.size() - rec_len - offset - sizeof(wchar_t);
      if (room > 65536)
        room = 65536;
      DWORD elapsed = ::GetTickCount() - deadline_tick;
      DWORD remain =
          (timeoutMs == 0) ? 0 : ((elapsed >= timeoutMs) ? 1 : (timeoutMs - elapsed));
      DWORD chunk = ReadPipeOnce(pipe, ctx->buffer.data() + rec_len + offset,
                                 static_cast<DWORD>(room), remain,
                                 &more_data);
      offset += chunk;
      if (offset > max_body)
        throw static_cast<DWORD>(ERROR_BUFFER_OVERFLOW);
      if (!more_data)
        break;
    }
    ctx->response_body_bytes = offset;
    // 预留结尾 NUL（HandleResponseData 会再写一次）。
    reinterpret_cast<wchar_t*>(ctx->buffer.data() + rec_len)[offset / sizeof(wchar_t)] = L'\0';
  } else {
    // 无正文时清掉旧正文头两个字符，HandleResponseData 也会因长度 0 直接返回。
    if (ctx->buffer.size() >= rec_len + sizeof(wchar_t))
      memset(ctx->buffer.data() + rec_len, 0, sizeof(wchar_t));
  }
  ctx->has_body = false;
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
