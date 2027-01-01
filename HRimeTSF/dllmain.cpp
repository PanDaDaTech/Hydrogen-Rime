// dllmain.cpp : Defines the entry point for the DLL application.
#include "stdafx.h"
#include "Globals.h"
#include <stdio.h>
#include <Windows.h>
#include <DbgHelp.h>
#include <tchar.h>
#include <time.h>
#pragma comment(lib, "DbgHelp.lib")

LONG WINAPI _UnhandledExceptionFilter(EXCEPTION_POINTERS* pExceptionPointers) {
  TCHAR szFileName[MAX_PATH];
  TCHAR szAppName[MAX_PATH];
  TCHAR szDllName[MAX_PATH];
  DWORD dwProcessId = GetCurrentProcessId();
  SYSTEMTIME st;
  TCHAR szDateTime[20];  // 用于存储日期时间字符串
  // 获取当前系统时间
  GetLocalTime(&st);
  // 格式化日期时间字符串
  _stprintf_s(szDateTime, 20, _T("%04d%02d%02d-%02d%02d%02d"), st.wYear,
              st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond);
  // 获取应用程序名称
  GetModuleFileName(NULL, szAppName, MAX_PATH);
  // 从完整路径中提取应用程序名称
  TCHAR* pszBaseName = _tcsrchr(szAppName, '\\');
  if (pszBaseName) {
    pszBaseName++;  // 移过 '\\'
  } else {
    pszBaseName = szAppName;
  }
  // 获取当前dll模块的文件名
  GetModuleFileName(g_hInst, szDllName, MAX_PATH);
  TCHAR* pszDllBaseName = _tcsrchr(szDllName, '\\');
  if (pszDllBaseName) {
    pszDllBaseName++;  // 移过 '\\'
  } else {
    pszDllBaseName = szDllName;
  }
  WCHAR _path[MAX_PATH] = {0};
  // default location
  ExpandEnvironmentStringsW(L"%TEMP%\\rime.hrime", _path, _countof(_path));
  // 构造 dump 文件名：应用程序名称-DLL名称-时间.进程号.dmp
  _stprintf_s(szFileName, MAX_PATH, _T("%s\\%s-%s-%s.%lu.dmp"), _path,
              pszBaseName, pszDllBaseName, szDateTime, dwProcessId);
  HANDLE hDumpFile = CreateFile(szFileName, GENERIC_WRITE, 0, NULL,
                                CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
  if (hDumpFile != INVALID_HANDLE_VALUE) {
    MINIDUMP_EXCEPTION_INFORMATION dumpInfo;
    dumpInfo.ExceptionPointers = pExceptionPointers;
    dumpInfo.ThreadId = GetCurrentThreadId();
    dumpInfo.ClientPointers = TRUE;
    MiniDumpWriteDump(GetCurrentProcess(), dwProcessId, hDumpFile,
                      MiniDumpNormal, &dumpInfo, NULL, NULL);
    CloseHandle(hDumpFile);
  }
  return EXCEPTION_EXECUTE_HANDLER;
}

HANDLE OpenSharedTsfLog();

static int QueryAppContainerFlag() {
  HANDLE tok = NULL;
  if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &tok))
    return -1;
  DWORD isAc = 0, cb = sizeof(isAc);
  BOOL ok = GetTokenInformation(tok, TokenIsAppContainer, &isAc, cb, &cb);
  CloseHandle(tok);
  return ok ? (int)isAc : -1;
}

static void DllLoadLog(HINSTANCE hInstance) {
  SYSTEMTIME st;
  GetLocalTime(&st);
  wchar_t mod[MAX_PATH] = {0};
  GetModuleFileNameW(hInstance, mod, MAX_PATH);
  wchar_t exe[MAX_PATH] = {0};
  GetModuleFileNameW(NULL, exe, MAX_PATH);
  char mod8[MAX_PATH] = {0}, exe8[MAX_PATH] = {0};
  WideCharToMultiByte(CP_UTF8, 0, mod, -1, mod8, MAX_PATH - 1, nullptr, nullptr);
  WideCharToMultiByte(CP_UTF8, 0, exe, -1, exe8, MAX_PATH - 1, nullptr, nullptr);
  char line[1400];
  int n = _snprintf_s(
      line, _countof(line), _TRUNCATE,
      "[%02u:%02u:%02u.%03u] [%lu:%lu] dll-load mod=%s exe=%s appc=%d\r\n",
      st.wHour, st.wMinute, st.wSecond, st.wMilliseconds,
      (unsigned long)GetCurrentProcessId(), (unsigned long)GetCurrentThreadId(),
      mod8, exe8, QueryAppContainerFlag());
  if (n <= 0)
    return;
  HANDLE hl = INVALID_HANDLE_VALUE;
  wchar_t temp[MAX_PATH] = {0};
  if (GetEnvironmentVariableW(L"TEMP", temp, MAX_PATH) != 0) {
    wchar_t path[MAX_PATH * 2] = {0};
    _snwprintf_s(path, _countof(path), _TRUNCATE, L"%ls\\hrime_tsf.log", temp);
    hl = CreateFileW(path, FILE_APPEND_DATA,
                     FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_ALWAYS,
                     FILE_ATTRIBUTE_NORMAL, NULL);
  }
  if (hl != INVALID_HANDLE_VALUE) {
    DWORD written = 0;
    WriteFile(hl, line, (DWORD)n, &written, NULL);
  }
  // 同时写一份到共享目录（AppContainer 的 %TEMP% 重定向时也能收到）。
  HANDLE hs = OpenSharedTsfLog();
  if (hs != INVALID_HANDLE_VALUE) {
    DWORD written = 0;
    WriteFile(hs, line, (DWORD)n, &written, NULL);
    CloseHandle(hs);
  } else if (hl != INVALID_HANDLE_VALUE) {
    char errline[256];
    int en = _snprintf_s(errline, _countof(errline), _TRUNCATE,
                         "    shared-log-open-failed gle=%lu\r\n",
                         (unsigned long)GetLastError());
    if (en > 0) {
      DWORD written = 0;
      WriteFile(hl, errline, (DWORD)en, &written, NULL);
    }
  }
  if (hl != INVALID_HANDLE_VALUE)
    CloseHandle(hl);
}

BOOL WINAPI DllMain(HINSTANCE hInstance, DWORD dwReason, LPVOID pvReserved) {
  switch (dwReason) {
    case DLL_PROCESS_ATTACH:
      g_hInst = hInstance;
      DisableThreadLibraryCalls(hInstance);
      DllLoadLog(hInstance);
      SetUnhandledExceptionFilter(_UnhandledExceptionFilter);
      if (!InitializeCriticalSectionAndSpinCount(&g_cs, 0))
        return FALSE;
      break;
    case DLL_PROCESS_DETACH:
      DeleteCriticalSection(&g_cs);
      break;
  }
  return TRUE;
}
