#pragma once
#include <string>
#include <vector>
#include <memory>
#include <windows.h>
#include <boost/interprocess/streams/bufferstream.hpp>
#include <boost/thread.hpp>
#include <boost/thread/tss.hpp>

namespace hrime {

// Upper bounds for client-side pipe I/O. HRimeTSF callbacks run on
// application UI threads; blocking forever on a slow or hung HRimeServer
// freezes the app (and, through CTF, the shell), so every wait is bounded.
inline constexpr DWORD kClientConnectTimeoutMs = 1000;
inline constexpr DWORD kClientIoTimeoutMs = 2000;

class PipeChannelBase {
 public:
  using Stream = boost::interprocess::wbufferstream;

  struct ChannelContext {
    std::vector<char> buffer;
    std::unique_ptr<Stream> write_stream;
    bool has_body;
    // 本次响应正文（ReceiveBuffer() 起）的字节数；0 表示无正文。
    size_t response_body_bytes;

    ChannelContext(size_t bs)
        : buffer(bs, 0), has_body(false), response_body_bytes(0) {}
  };

  PipeChannelBase(std::wstring&& pn_cmd,
                  size_t bs,
                  SECURITY_ATTRIBUTES* s,
                  DWORD io_timeout_ms);
  ~PipeChannelBase();

  // 最近一次客户端 _Ensure 失败的 Win32 错误码（成功时为 0）。
  DWORD LastConnectError() const { return last_connect_error_; }

 protected:
  /* To ensure connection before operation */
  bool _Ensure();
  /* Connect pipe as client */
  HANDLE _Connect(const wchar_t* name);
  /* To reconnect message pipe */
  void _Reconnect();
  /* Try to connect for one time */
  HANDLE _TryConnect();
  /* Write with an optional upper bound (0 = block until done) */
  size_t _WritePipe(HANDLE p, size_t s, char* b, DWORD timeoutMs = 0);
  void _FinalizePipe(HANDLE& p);
  void _Receive(HANDLE pipe, LPVOID msg, size_t rec_len);
  /* 客户端响应读取：读结果码并按消息边界读全正文，超时或出错抛 DWORD */
  void _ReceiveWithTimeout(HANDLE pipe,
                           LPVOID msg,
                           size_t rec_len,
                           DWORD timeoutMs);
  /* Try to get a connection from client */
  HANDLE _ConnectServerPipe(std::wstring& pn);
  inline bool _Invalid(HANDLE p) const { return p == INVALID_HANDLE_VALUE; }

  HANDLE* _GetPipeHandle() const {
    if (!hpipe_ptr.get()) {
      hpipe_ptr.reset(new HANDLE(INVALID_HANDLE_VALUE));
    }
    return hpipe_ptr.get();
  }

  ChannelContext* _GetContext() const {
    if (!context.get()) {
      context.reset(new ChannelContext(buff_size));
    }
    return context.get();
  }

 protected:
  std::wstring pname;
  // Thread-local pipe handle for isolation
  mutable boost::thread_specific_ptr<HANDLE> hpipe_ptr;
  const size_t buff_size;
  // Thread-local context for buffer and state
  mutable boost::thread_specific_ptr<ChannelContext> context;
  // 0 = blocking (server side); > 0 = bounded waits (client side)
  DWORD io_timeout_ms_;
  DWORD last_connect_error_ = 0;

 private:
  /* Security attributes */
  SECURITY_ATTRIBUTES* sa;
};

/* Pipe based IPC channel */
template <typename _TyMsg,
          typename _TyRes = DWORD,
          size_t _MsgSize = sizeof(_TyMsg),
          size_t _ResSize = sizeof(_TyRes)>
class PipeChannel : public PipeChannelBase {
 public:
  /* Type definitions */

  using Ptr = std::shared_ptr<PipeChannel>;
  using UPtr = std::unique_ptr<PipeChannel>;
  using Msg = _TyMsg;
  using Res = _TyRes;

  enum class ChannalCommand { NEW_MSG_PIPE, REFRESH };

 public:
  PipeChannel(std::wstring&& pn_cmd,
              SECURITY_ATTRIBUTES* s = NULL,
              size_t bs = 64 * 1024,
              DWORD io_timeout_ms = 0)
      : PipeChannelBase(std::move(pn_cmd), bs, s, io_timeout_ms) {}

 public:
  /* Common pipe operations */

  bool Connect() { return _Ensure(); }
  bool Connected() const {
    HANDLE* phandle = _GetPipeHandle();
    return !_Invalid(*phandle);
  }
  void Disconnect() {
    HANDLE* phandle = _GetPipeHandle();
    _FinalizePipe(*phandle);
  }

  /* Write data to buffer */

  template <typename _TyWrite>
  void Write(_TyWrite cnt) {
    _GetContext()->has_body = true;
    _BufferWriteStream() << cnt;
  }

  /* Write data to buffer */
  template <typename _TyWrite>
  PipeChannel& operator<<(_TyWrite cnt) {
    Write(cnt);
    return *this;
  }

  _TyRes Transact(Msg& msg) {
    if (!_Ensure()) {
      throw static_cast<DWORD>(ERROR_PIPE_BUSY);
    }
    HANDLE* phandle = _GetPipeHandle();
    try {
      _Send(*phandle, msg);
      return _ReceiveResponse();
    } catch (...) {
      ClearBufferStream();
      _FinalizePipe(*phandle);
      throw;
    }
  }

  void ClearBufferStream() {
    auto ctx = _GetContext();
    ctx->has_body = false;
    if (ctx->write_stream != nullptr) {
      ctx->write_stream.reset(nullptr);
    }
  }

  char* SendBuffer() const { return _GetContext()->buffer.data() + _MsgSize; }

  char* ReceiveBuffer() const { return _GetContext()->buffer.data() + _ResSize; }

  template <typename _TyHandler>
  bool HandleResponseData(_TyHandler const& handler) {
    auto ctx = _GetContext();
    if (!handler || ctx->response_body_bytes == 0) {
      return false;
    }
    // 按实际读到的 UTF-16 长度交给解析器，避免尾部 NUL 或上一条残留内容。
    UINT chars = static_cast<UINT>(ctx->response_body_bytes / sizeof(wchar_t));
    if ((ctx->response_body_bytes % sizeof(wchar_t)) != 0 || chars == 0)
      return false;
    if (ctx->buffer.size() <
        _ResSize + (static_cast<size_t>(chars) + 1) * sizeof(wchar_t))
      ctx->buffer.resize(_ResSize + (static_cast<size_t>(chars) + 1) * sizeof(wchar_t),
                         0);
    reinterpret_cast<wchar_t*>(ctx->buffer.data() + _ResSize)[chars] = L'\0';
    return handler(reinterpret_cast<LPWSTR>(ctx->buffer.data() + _ResSize),
                   chars);
  }

 protected:
  void _Send(HANDLE pipe, Msg& msg) {
    auto ctx = _GetContext();
    char* pbuff = ctx->buffer.data();

    *reinterpret_cast<Msg*>(pbuff) = msg;
    size_t body_bytes = 0;
    if (ctx->has_body && ctx->write_stream) {
      std::streampos pos = ctx->write_stream->tellp();
      if (pos != std::streampos(-1)) {
        body_bytes = static_cast<size_t>(pos) * sizeof(wchar_t);
      }
    }
    size_t data_sz = ctx->has_body ? (_MsgSize + body_bytes) : _MsgSize;
    if (data_sz > ctx->buffer.size())
      data_sz = ctx->buffer.size();

    try {
      _WritePipe(pipe, data_sz, pbuff, io_timeout_ms_);
    } catch (...) {
      // 写失败时部分字节可能已被服务端消费，不能换管道静默重发；句柄由 Transact 统一关闭。
      ClearBufferStream();
      throw;
    }
    ClearBufferStream();
  }

  _TyRes _ReceiveResponse() {
    HANDLE* phandle = _GetPipeHandle();
    _TyRes result = _TyRes();
    try {
      if (io_timeout_ms_ > 0)
        _ReceiveWithTimeout(*phandle, &result, sizeof(result), io_timeout_ms_);
      else
        _Receive(*phandle, &result, sizeof(result));
    } catch (...) {
      // 读失败后管道里可能残留半条消息，直接断开，下条请求重连新管道。
      _FinalizePipe(*phandle);
      throw;
    }
    return result;
  }

  Stream& _BufferWriteStream() {
    auto ctx = _GetContext();
    if (ctx->buffer.size() < buff_size)
      ctx->buffer.resize(buff_size, 0);
    if (ctx->write_stream == nullptr) {
      char* pbuff = ctx->buffer.data() + _MsgSize;
      memset(pbuff, 0, ctx->buffer.size() - _MsgSize);
      ctx->write_stream =
          std::make_unique<Stream>((wchar_t*)pbuff, _SendBufferSizeW());
    }
    return *ctx->write_stream;
  }

 private:
  inline size_t _SendBufferSizeW() const {
    return (buff_size - _MsgSize) / sizeof(wchar_t);
  }

  inline size_t _ReceiveBufferSizeW() const {
    return (buff_size - _ResSize) / sizeof(wchar_t);
  }
};
};  // namespace hrime
