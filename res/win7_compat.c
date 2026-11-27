/*
 * Windows 7 兼容垫片（Windows 7 SP1 / 8 / 8.1 / 10 / 11 通用）
 * ================================================================
 *
 * 背景
 *   本程序用 Rust + Slint 构建。Rust 官方从 1.78 起把 *-pc-windows-*
 *   目标的最低系统要求提升到 Windows 10，其标准库与 Slint 依赖链会
 *   静态导入若干 Windows 8 / Windows 10 才引入的 API。
 *   PE 静态导入表在「加载时」解析——只要 DLL 或导出函数缺失，进程就会
 *   在 main 之前直接失败，弹出「找不到 XXX.dll / 入口点」。
 *
 * 覆盖清单
 *   api-ms-win-core-synch-l1-2-0.dll  (Win8+)   WaitOnAddress / WakeByAddressAll / WakeByAddressSingle
 *   bcryptprimitives.dll              (Win10+)  ProcessPrng
 *   combase.dll                       (Win8+)   CoCreateFreeThreadedMarshaler -> 转发到 Win7 的 ole32
 *   api-ms-win-core-winrt-error-*.dll (Win8+)   RoOriginateErrorW              -> 空实现
 *   kernel32.dll                      (Win8+)   GetSystemTimePreciseAsFileTime -> 退化为 GetSystemTimeAsFileTime
 *
 * 机制
 *   本文件直接定义 __imp_<符号名> 数据符号（指向等价实现）。
 *   linker-wrapper.sh 把本文件的目标文件排在链接命令行最前面，
 *   链接器遇到对 __imp_<符号名> 的引用时先在本地找到定义，就不会
 *   再从 libwindows.a / libsynchronization.a 拉入导入桩，
 *   PE 导入表里因此不再出现这些 API。
 */

#include <windows.h>
#include <string.h>

/* ================= 1. 等待 / 唤醒 =================
 * 用「临界区 + 自动重置事件」模拟系统语义：
 * 若 *Address 与 CompareAddress 内容相同则阻塞，直到被唤醒或超时。
 */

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

BOOL WINAPI WaitOnAddress(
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

    /* 值不同：立即返回，符合系统语义 */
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
        /* 槽位耗尽：退化为极短睡眠，避免死等 */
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

VOID WINAPI WakeByAddressSingle(PVOID Address)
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

VOID WINAPI WakeByAddressAll(PVOID Address)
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

/* ================= 2. 随机数 =================
 * ProcessPrng 是 Win10 的。Win7 起就有 advapi32!SystemFunction036
 * （即 RtlGenRandom），随机源相同，质量无差别。
 */

typedef BOOLEAN (APIENTRY *RtlGenRandomFn)(PVOID, ULONG);

BOOL WINAPI ProcessPrng(unsigned char *pbData, size_t cbData)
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

/* ================= 3. 自由线程封送器 =================
 * combase.dll 是 Win8 才拆出来的；同一函数在 Win7 的 ole32.dll 里就有。
 */

typedef HRESULT (WINAPI *CoCreateFreeThreadedMarshalerFn)(LPUNKNOWN, LPUNKNOWN *);

HRESULT WINAPI CoCreateFreeThreadedMarshaler(LPUNKNOWN pUnkOuter, LPUNKNOWN *ppUnkInner)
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

/* ================= 4. WinRT 错误上报 =================
 * 仅用于把错误信息挂到调试器，Win7 上无此机制，静默丢弃即可。
 */

HRESULT WINAPI RoOriginateErrorW(HRESULT error, UINT32 cchMax, const WCHAR *pszMessage)
{
    (void)error;
    (void)cchMax;
    (void)pszMessage;
    return error;
}

/* ================= 5. 高精度系统时间 =================
 * GetSystemTimePreciseAsFileTime 是 Win8 才有的。Win7 上退化为
 * GetSystemTimeAsFileTime（精度约 15.6ms）。本程序对时间精度无要求。
 */

void WINAPI GetSystemTimePreciseAsFileTime(LPFILETIME lpSystemTimeAsFileTime)
{
    GetSystemTimeAsFileTime(lpSystemTimeAsFileTime);
}

/* ================= 定义导入指针符号 =================
 * 名字必须与系统导入表里的 __imp_XXX 完全一致。
 * 链接器优先采用本文件定义，不再从导入库拉入桩代码。
 */

void *__imp_WaitOnAddress                 = (void *)WaitOnAddress;
void *__imp_WakeByAddressAll              = (void *)WakeByAddressAll;
void *__imp_WakeByAddressSingle           = (void *)WakeByAddressSingle;
void *__imp_ProcessPrng                   = (void *)ProcessPrng;
void *__imp_CoCreateFreeThreadedMarshaler = (void *)CoCreateFreeThreadedMarshaler;
void *__imp_RoOriginateErrorW             = (void *)RoOriginateErrorW;
void *__imp_GetSystemTimePreciseAsFileTime= (void *)GetSystemTimePreciseAsFileTime;
