#include "RuntimeApiFixture.hpp"

#include <cstring>

using namespace Qt::StringLiterals;
extern "C" {
void* kodosi_start(const kodosi_callbacks_t* callbacks, uintptr_t, void* userdata)
{
    runtime_fixture::callbacks = *callbacks;
    runtime_fixture::userdata = userdata;
    return runtime_fixture::allowStart ? reinterpret_cast<void*>(1) : nullptr;
}
void kodosi_stop(void*)
{
    runtime_fixture::callbacks = {};
    runtime_fixture::userdata = nullptr;
}
int32_t kodosi_last_start_failure(kodosi_start_failure_t* out)
{
    if (!runtime_fixture::startFailure)
        return 0;
    *out = *runtime_fixture::startFailure;
    return 1;
}
int32_t kodosi_host_stop(int32_t, int32_t)
{
    ++runtime_fixture::hostStops;
    return KODOSI_HOST_STOP_ACCEPTED;
}
uint32_t kodosi_abi_version()
{
    return KODOSI_FFI_ABI_VERSION;
}
uint32_t kodosi_protocol_version()
{
    return KODOSI_PROTOCOL_VERSION;
}
int32_t kodosi_failure_words(int32_t, char* out, uintptr_t)
{
    *out = '\0';
    return 1;
}
int64_t kodosi_next_event(void*, char* pipe, uint8_t* out, uintptr_t capacity)
{
    if (runtime_fixture::events.isEmpty())
        return 0;
    const auto& [from, bytes] = runtime_fixture::events.first();
    qstrncpy(pipe, from.constData(), KODOSI_PIPE_NAME_BYTES);
    const auto length = bytes.size();
    if (static_cast<uintptr_t>(length) <= capacity)
        memcpy(out, runtime_fixture::events.takeFirst().second.constData(), static_cast<size_t>(length));
    return length;
}
int32_t kodosi_pipe_send(void*, const char*, const uint8_t*, uintptr_t)
{
    return KODOSI_FFI_RUNTIME_STOPPED;
}
int32_t kodosi_send_command(void*, const uint8_t* bytes, uintptr_t size)
{
    runtime_fixture::lastCommand
        = QByteArray(reinterpret_cast<const char*>(bytes), static_cast<qsizetype>(size));
    return KODOSI_FFI_OK;
}
int32_t kodosi_terminal_input(void*, uint64_t, const uint8_t*, uintptr_t)
{
    return KODOSI_FFI_RUNTIME_STOPPED;
}
int32_t kodosi_terminal_connect(void*, const char*, uint64_t)
{
    return KODOSI_FFI_RUNTIME_STOPPED;
}
int32_t kodosi_terminal_disconnect(void*, uint64_t)
{
    return KODOSI_FFI_RUNTIME_STOPPED;
}
int32_t kodosi_video_watch(void*, const char* pipe)
{
    runtime_fixture::videoCalls.append(u"watch "_s + QString::fromUtf8(pipe));
    return KODOSI_FFI_OK;
}
int32_t kodosi_video_unwatch(void*, const char* pipe)
{
    runtime_fixture::videoCalls.append(u"unwatch "_s + QString::fromUtf8(pipe));
    return KODOSI_FFI_OK;
}
}
