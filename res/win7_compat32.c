/*
 * Windows 7 兼容垫片 —— 32 位版本
 * ================================================================
 *
 * 说明见 win7_compat.c。
 *
 * 32 位 MinGW（stdcall）的导入符号命名规则与 64 位不同：
 *   __imp__ProcessPrng@8                （一个下划线前缀 + @参数字节数）
 * 因此这里用 asm 标签把数据符号声明成链接器期望的确切名字。
 */

#include <windows.h>
#include <string.h>

/* ================= 等待 / 唤醒 ================= */

#define MAX_WAITERS 64

typedef struct {
    PVOID  address;
    SIZE_T size;
    HANDLE event;
    LONG   active;
} Waiter;

static CRITICAL_SECTION g_lock;
static volatile LONG    g_init = 0;
static Waiter           g_waiters[MAX_WAITERS];

static void compat_init(void)
{
    if (InterlockedCompareExchange(&g_init, 1, 0) == 0) {
        InitializeCriticalSection(&g_lock);
        InterlockedExchange(&g_init, 2);
    } else {
        while (InterlockedCompareExchange(&g_init, 2, 2) != 2) {
            Sleep(0);
        }
    }
}

static BOOL WINAPI do_WaitOnAddress(
    volatile VOID *Address,
    PVOID CompareAddress,
    SIZE_T AddressSize,
    DWORD dwMilliseconds)
{
    int     slot = -1;
    Waiter *w    = NULL;
    DWORD   r;

    compat_init();

    if (AddressSize == 0 || AddressSize > sizeof(ULONG64)) {
        SetLastError(ERROR_INVALID_PARAMETER);
        return FALSE;
    }

    EnterCriticalSection(&g_lock);

    if (memcmp((const void *)Address, CompareAddress, AddressSize) != 0) {
        LeaveCriticalSection(&g_lock);
        SetLastError(ERROR_TIMEOUT);
        return FALSE;
    }

    for (int i = 0; i < MAX_WAITERS; i++) {
        if (InterlockedCompareExchange(&g_waiters[i].active, 1, 0) == 0) {
            slot = i;
            w    = &g_waiters[i];
            break;
        }
    }

    if (slot < 0) {
        LeaveCriticalSection(&g_lock);
        Sleep(dwMilliseconds == INFINITE ? 1
                                         : (dwMilliseconds > 20 ? 20 : dwMilliseconds));
        SetLastError(ERROR_TIMEOUT);
        return FALSE;
    }

    w->address = (PVOID)Address;
    w->size    = AddressSize;
    if (w->event == NULL) {
        w->event = CreateEventW(NULL, FALSE, FALSE, NULL);
    } else {
        ResetEvent(w->event);
    }

    LeaveCriticalSection(&g_lock);

    r = WaitForSingleObject(w->event, dwMilliseconds);

    EnterCriticalSection(&g_lock);
    w->address = NULL;
    w->size    = 0;
    InterlockedExchange(&w->active, 0);
    LeaveCriticalSection(&g_lock);

    if (r == WAIT_OBJECT_0) {
        return TRUE;
    }
    SetLastError(ERROR_TIMEOUT);
    return FALSE;
}

static VOID WINAPI do_WakeByAddressSingle(PVOID Address)
{
    compat_init();
    EnterCriticalSection(&g_lock);
    for (int i = 0; i < MAX_WAITERS; i++) {
        if (g_waiters[i].active && g_waiters[i].address == Address) {
            SetEvent(g_waiters[i].event);
            break;
        }
    }
    LeaveCriticalSection(&g_lock);
}

static VOID WINAPI do_WakeByAddressAll(PVOID Address)
{
    compat_init();
    EnterCriticalSection(&g_lock);
    for (int i = 0; i < MAX_WAITERS; i++) {
        if (g_waiters[i].active && g_waiters[i].address == Address) {
            SetEvent(g_waiters[i].event);
        }
    }
    LeaveCriticalSection(&g_lock);
}

/* ================= 随机数 ================= */

typedef BOOLEAN (APIENTRY *RtlGenRandomFn)(PVOID, ULONG);

static BOOL WINAPI do_ProcessPrng(unsigned char *pbData, size_t cbData)
{
    static RtlGenRandomFn fn = NULL;

    if (fn == NULL) {
        HMODULE h = LoadLibraryA("advapi32.dll");
        if (h) {
            fn = (RtlGenRandomFn)GetProcAddress(h, "SystemFunction036");
        }
    }
    if (fn == NULL) {
        return FALSE;
    }

    while (cbData > 0) {
        ULONG chunk = (cbData > 0x10000000UL) ? 0x10000000UL : (ULONG)cbData;
        if (!fn(pbData, chunk)) {
            return FALSE;
        }
        pbData += chunk;
        cbData -= chunk;
    }
    return TRUE;
}

/* ================= 自由线程封送器 ================= */

typedef HRESULT (WINAPI *CoCreateFreeThreadedMarshalerFn)(LPUNKNOWN, LPUNKNOWN *);

static HRESULT WINAPI do_CoCreateFreeThreadedMarshaler(LPUNKNOWN pUnkOuter, LPUNKNOWN *ppUnkInner)
{
    static CoCreateFreeThreadedMarshalerFn fn = NULL;

    if (fn == NULL) {
        HMODULE h = LoadLibraryA("ole32.dll");
        if (h) {
            fn = (CoCreateFreeThreadedMarshalerFn)GetProcAddress(h, "CoCreateFreeThreadedMarshaler");
        }
    }
    if (fn == NULL) {
        if (ppUnkInner) {
            *ppUnkInner = NULL;
        }
        return E_NOTIMPL;
    }
    return fn(pUnkOuter, ppUnkInner);
}

/* ================= WinRT 错误上报 ================= */

static HRESULT WINAPI do_RoOriginateErrorW(HRESULT error, UINT32 cchMax, const WCHAR *pszMessage)
{
    (void)error;
    (void)cchMax;
    (void)pszMessage;
    return error;
}

/* ================= 高精度系统时间 ================= */

static void WINAPI do_GetSystemTimePreciseAsFileTime(LPFILETIME lpSystemTimeAsFileTime)
{
    GetSystemTimeAsFileTime(lpSystemTimeAsFileTime);
}

/* ================= 导出为 32 位 stdcall 同名函数 =================
 * 32 位 MinGW 下 Rust 标准库直接引用真实函数名（如 _WaitOnAddress@16），
 * 而不是导入指针，所以这里用 asm 标签把函数绑定到确切符号名。
 */

BOOL WINAPI Impl_WaitOnAddress(volatile VOID *a, PVOID b, SIZE_T c, DWORD d)
    __asm__("_WaitOnAddress@16");
BOOL WINAPI Impl_WaitOnAddress(volatile VOID *a, PVOID b, SIZE_T c, DWORD d)
{ return do_WaitOnAddress(a, b, c, d); }

VOID WINAPI Impl_WakeByAddressAll(PVOID a) __asm__("_WakeByAddressAll@4");
VOID WINAPI Impl_WakeByAddressAll(PVOID a) { do_WakeByAddressAll(a); }

VOID WINAPI Impl_WakeByAddressSingle(PVOID a) __asm__("_WakeByAddressSingle@4");
VOID WINAPI Impl_WakeByAddressSingle(PVOID a) { do_WakeByAddressSingle(a); }

/* 以下三个在 32 位 std 中通过 __imp_ 引用 */
void *imp_ProcessPrng __asm__("__imp_ProcessPrng") = (void *)do_ProcessPrng;
void *imp_CoCreateFreeThreadedMarshaler __asm__("__imp_CoCreateFreeThreadedMarshaler") = (void *)do_CoCreateFreeThreadedMarshaler;
void *imp_RoOriginateErrorW __asm__("__imp_RoOriginateErrorW") = (void *)do_RoOriginateErrorW;
void *imp_GetSystemTimePreciseAsFileTime __asm__("__imp_GetSystemTimePreciseAsFileTime") = (void *)do_GetSystemTimePreciseAsFileTime;
