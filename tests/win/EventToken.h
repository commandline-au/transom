// The Windows SDK's EventToken.h, which mingw-w64 lacks; WebView2.h needs
// only this type from it.
#pragma once
typedef struct EventRegistrationToken {
    __int64 value;
} EventRegistrationToken;
