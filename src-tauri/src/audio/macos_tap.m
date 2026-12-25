#import <Foundation/Foundation.h>
#import <AppKit/AppKit.h>
#import <CoreAudio/CoreAudio.h>
#import <CoreAudio/AudioHardwareTapping.h>
#import <CoreAudio/CATapDescription.h>
#import <AudioToolbox/AudioToolbox.h>
#import <CoreMedia/CoreMedia.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <math.h>
#include <string.h>
#include <stdlib.h>

typedef void (*AudioSampleCallback)(const float *samples, size_t count, uint32_t sample_rate, void *user_data);

typedef struct MacSystemAudioHandle {
    BOOL using_tap;
    AudioObjectID tap_id;
    AudioObjectID agg_device_id;
    AudioDeviceIOProcID io_proc_id;
    dispatch_queue_t io_queue;
    double sample_rate;
    uint32_t channels;

    // ScreenCaptureKit fallback (macOS 13.0 - 14.1)
    void *sck_stream;   // CF-retained SCStream
    void *sck_delegate; // CF-retained delegate
    dispatch_queue_t sck_queue;

    AudioSampleCallback callback;
    void *user_data;
} MacSystemAudioHandle;

static void copy_error(char *buf, size_t buf_len, NSString *msg) {
    if (!buf || buf_len == 0) return;
    const char *cstr = msg ? [msg UTF8String] : "Unknown macOS audio capture error";
    if (!cstr) cstr = "Unknown error";
    strncpy(buf, cstr, buf_len - 1);
    buf[buf_len - 1] = '\0';
}

// Helper: mix float AudioBufferList into a mono stack buffer (no heap alloc on RT thread)
static void emit_float_audio_buffer_list(
    const AudioBufferList *abl,
    AudioSampleCallback callback,
    void *user_data,
    uint32_t sample_rate
) {
    if (!abl || !callback || abl->mNumberBuffers == 0) return;

    float stack_buf[4096];
    if (abl->mNumberBuffers == 1) {
        const AudioBuffer *b = &abl->mBuffers[0];
        if (!b->mData || b->mDataByteSize < sizeof(float)) return;
        uint32_t ch = b->mNumberChannels > 0 ? b->mNumberChannels : 1;
        size_t total_floats = b->mDataByteSize / sizeof(float);
        size_t frames = total_floats / ch;
        const float *src = (const float *)b->mData;
        if (ch == 1) {
            callback(src, frames, sample_rate, user_data);
        } else {
            size_t offset = 0;
            while (offset < frames) {
                size_t chunk = frames - offset;
                if (chunk > 4096) chunk = 4096;
                float inv = 1.0f / (float)ch;
                for (size_t i = 0; i < chunk; i++) {
                    float sum = 0.0f;
                    const float *frame = src + (offset + i) * ch;
                    for (uint32_t c = 0; c < ch; c++) {
                        sum += frame[c];
                    }
                    stack_buf[i] = sum * inv;
                }
                callback(stack_buf, chunk, sample_rate, user_data);
                offset += chunk;
            }
        }
    } else {
        // Non-interleaved multi-buffer: mix all buffers down to mono
        const AudioBuffer *b0 = &abl->mBuffers[0];
        if (!b0->mData || b0->mDataByteSize < sizeof(float)) return;
        size_t frames = b0->mDataByteSize / sizeof(float);
        UInt32 num_bufs = abl->mNumberBuffers;
        size_t offset = 0;
        while (offset < frames) {
            size_t chunk = frames - offset;
            if (chunk > 4096) chunk = 4096;
            memset(stack_buf, 0, chunk * sizeof(float));
            UInt32 active = 0;
            for (UInt32 bi = 0; bi < num_bufs; bi++) {
                const AudioBuffer *b = &abl->mBuffers[bi];
                if (!b->mData || b->mDataByteSize < (offset + chunk) * sizeof(float)) continue;
                const float *src = ((const float *)b->mData) + offset;
                for (size_t i = 0; i < chunk; i++) {
                    stack_buf[i] += src[i];
                }
                active++;
            }
            if (active > 0) {
                float inv = 1.0f / (float)active;
                for (size_t i = 0; i < chunk; i++) {
                    stack_buf[i] *= inv;
                }
                callback(stack_buf, chunk, sample_rate, user_data);
            }
            offset += chunk;
        }
    }
}

API_AVAILABLE(macos(13.0))
@interface StarSCKAudioDelegate : NSObject <SCStreamOutput, SCStreamDelegate>
@property (nonatomic, assign) AudioSampleCallback callback;
@property (nonatomic, assign) void *userData;
@end

API_AVAILABLE(macos(13.0))
@implementation StarSCKAudioDelegate

- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sampleBuffer ofType:(SCStreamOutputType)type {
    if (type != SCStreamOutputTypeAudio || !self.callback) return;
    if (!CMSampleBufferIsValid(sampleBuffer)) return;

    CMFormatDescriptionRef fmt = CMSampleBufferGetFormatDescription(sampleBuffer);
    const AudioStreamBasicDescription *asbd = fmt ? CMAudioFormatDescriptionGetStreamBasicDescription(fmt) : NULL;
    uint32_t sr = (asbd && asbd->mSampleRate > 0) ? (uint32_t)asbd->mSampleRate : 48000;

    AudioBufferList abl;
    CMBlockBufferRef blockBuf = NULL;
    OSStatus status = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
        sampleBuffer,
        NULL,
        &abl,
        sizeof(abl),
        NULL,
        NULL,
        kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment,
        &blockBuf
    );
    if (status == noErr) {
        emit_float_audio_buffer_list(&abl, self.callback, self.userData, sr);
        if (blockBuf) CFRelease(blockBuf);
    }
}

- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    (void)stream;
    (void)error;
}

@end

static NSString *copy_default_output_device_uid(void) {
    AudioObjectID device_id = kAudioObjectUnknown;
    UInt32 size = sizeof(device_id);

    AudioObjectPropertyAddress sys_addr = {
        kAudioHardwarePropertyDefaultSystemOutputDevice,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &sys_addr, 0, NULL, &size, &device_id) != noErr ||
        device_id == kAudioObjectUnknown) {
        AudioObjectPropertyAddress out_addr = {
            kAudioHardwarePropertyDefaultOutputDevice,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain
        };
        size = sizeof(device_id);
        if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &out_addr, 0, NULL, &size, &device_id) != noErr ||
            device_id == kAudioObjectUnknown) {
            return nil;
        }
    }

    CFStringRef uid_cf = NULL;
    size = sizeof(uid_cf);
    AudioObjectPropertyAddress uid_addr = {
        kAudioDevicePropertyDeviceUID,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    if (AudioObjectGetPropertyData(device_id, &uid_addr, 0, NULL, &size, &uid_cf) != noErr || !uid_cf) {
        return nil;
    }
    return (__bridge_transfer NSString *)uid_cf;
}

static int start_process_tap(MacSystemAudioHandle *h, char *err_buf, size_t err_len) {
    if (@available(macOS 14.2, *)) {
        CATapDescription *desc = [[CATapDescription alloc] initStereoGlobalTapButExcludeProcesses:@[]];
        if (!desc) {
            copy_error(err_buf, err_len, @"无法创建 CATapDescription");
            return -1;
        }
        desc.name = @"StarSpectrum Global Audio Tap";
        desc.UUID = [NSUUID UUID];
        desc.muteBehavior = CATapUnmuted;
        desc.privateTap = YES;

        AudioObjectID tap_id = kAudioObjectUnknown;
        OSStatus status = AudioHardwareCreateProcessTap(desc, &tap_id);
        if (status != noErr || tap_id == kAudioObjectUnknown) {
            copy_error(err_buf, err_len, [NSString stringWithFormat:@"需要“系统音频录音”权限才能捕获系统音频 (status=%d)", (int)status]);
            return -2;
        }

        // Read tap UID
        CFStringRef tap_uid_cf = NULL;
        UInt32 prop_size = sizeof(tap_uid_cf);
        AudioObjectPropertyAddress uid_addr = {
            kAudioTapPropertyUID,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain
        };
        status = AudioObjectGetPropertyData(tap_id, &uid_addr, 0, NULL, &prop_size, &tap_uid_cf);
        if (status != noErr || !tap_uid_cf) {
            AudioHardwareDestroyProcessTap(tap_id);
            copy_error(err_buf, err_len, [NSString stringWithFormat:@"读取 Tap UID 失败 (status=%d)", (int)status]);
            return -3;
        }
        NSString *tap_uid = (__bridge_transfer NSString *)tap_uid_cf;

        // Read tap format
        AudioStreamBasicDescription asbd;
        memset(&asbd, 0, sizeof(asbd));
        prop_size = sizeof(asbd);
        AudioObjectPropertyAddress fmt_addr = {
            kAudioTapPropertyFormat,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain
        };
        double sr = 48000.0;
        uint32_t ch = 2;
        if (AudioObjectGetPropertyData(tap_id, &fmt_addr, 0, NULL, &prop_size, &asbd) == noErr) {
            if (asbd.mSampleRate > 0) sr = asbd.mSampleRate;
            if (asbd.mChannelsPerFrame > 0) ch = asbd.mChannelsPerFrame;
        }

        // Create private aggregate device wrapping the tap, clocked by the default output device.
        NSString *agg_uid = [NSString stringWithFormat:@"com.starspectrum.tap.%@", [[NSUUID UUID] UUIDString]];
        NSString *output_uid = copy_default_output_device_uid();
        NSDictionary *sub_tap = @{
            @kAudioSubTapUIDKey: tap_uid,
            @kAudioSubTapDriftCompensationKey: @YES,
        };

        NSMutableDictionary *agg_desc = [@{
            @kAudioAggregateDeviceNameKey: @"StarSpectrum Tap Device",
            @kAudioAggregateDeviceUIDKey: agg_uid,
            @kAudioAggregateDeviceIsPrivateKey: @YES,
            @kAudioAggregateDeviceIsStackedKey: @NO,
            @kAudioAggregateDeviceTapListKey: @[sub_tap],
            @kAudioAggregateDeviceTapAutoStartKey: @YES,
        } mutableCopy];

        if (output_uid != nil && output_uid.length > 0) {
            agg_desc[@kAudioAggregateDeviceMainSubDeviceKey] = output_uid;
            agg_desc[@kAudioAggregateDeviceClockDeviceKey] = output_uid;
            agg_desc[@kAudioAggregateDeviceSubDeviceListKey] = @[
                @{ @kAudioSubDeviceUIDKey: output_uid }
            ];
        }

        AudioObjectID agg_id = kAudioObjectUnknown;
        status = AudioHardwareCreateAggregateDevice((__bridge CFDictionaryRef)agg_desc, &agg_id);
        if ((status != noErr || agg_id == kAudioObjectUnknown) && output_uid != nil) {
            // Retry once with tap-only aggregate dictionary if output subdevice pairing failed.
            NSDictionary *tap_only_desc = @{
                @kAudioAggregateDeviceNameKey: @"StarSpectrum Tap Device",
                @kAudioAggregateDeviceUIDKey: [NSString stringWithFormat:@"com.starspectrum.tap.%@", [[NSUUID UUID] UUIDString]],
                @kAudioAggregateDeviceIsPrivateKey: @YES,
                @kAudioAggregateDeviceIsStackedKey: @NO,
                @kAudioAggregateDeviceTapListKey: @[sub_tap],
                @kAudioAggregateDeviceTapAutoStartKey: @YES,
            };
            status = AudioHardwareCreateAggregateDevice((__bridge CFDictionaryRef)tap_only_desc, &agg_id);
        }
        if (status != noErr || agg_id == kAudioObjectUnknown) {
            AudioHardwareDestroyProcessTap(tap_id);
            copy_error(err_buf, err_len, [NSString stringWithFormat:@"创建私有聚合音频设备失败 (status=%d)", (int)status]);
            return -4;
        }

        dispatch_queue_t q = dispatch_queue_create("com.starspectrum.tap.io", DISPATCH_QUEUE_SERIAL);
        AudioSampleCallback cb = h->callback;
        void *ud = h->user_data;
        uint32_t sr_u32 = (uint32_t)llround(sr);

        AudioDeviceIOProcID io_proc = NULL;
        status = AudioDeviceCreateIOProcIDWithBlock(&io_proc, agg_id, q, ^(
            const AudioTimeStamp *inNow,
            const AudioBufferList *inInputData,
            const AudioTimeStamp *inInputTime,
            AudioBufferList *outOutputData,
            const AudioTimeStamp *inOutputTime
        ) {
            (void)inNow;
            (void)inInputTime;
            (void)outOutputData;
            (void)inOutputTime;
            if (!inInputData || inInputData->mNumberBuffers == 0) return;
            emit_float_audio_buffer_list(inInputData, cb, ud, sr_u32);
        });

        if (status != noErr || !io_proc) {
            AudioHardwareDestroyAggregateDevice(agg_id);
            AudioHardwareDestroyProcessTap(tap_id);
            copy_error(err_buf, err_len, [NSString stringWithFormat:@"创建音频 IO 回调失败 (status=%d)", (int)status]);
            return -5;
        }

        status = AudioDeviceStart(agg_id, io_proc);
        if (status != noErr) {
            AudioDeviceDestroyIOProcID(agg_id, io_proc);
            AudioHardwareDestroyAggregateDevice(agg_id);
            AudioHardwareDestroyProcessTap(tap_id);
            copy_error(err_buf, err_len, [NSString stringWithFormat:@"启动系统音频捕获失败，请检查“系统音频录音”权限 (status=%d)", (int)status]);
            return -6;
        }

        h->using_tap = YES;
        h->tap_id = tap_id;
        h->agg_device_id = agg_id;
        h->io_proc_id = io_proc;
        h->io_queue = q;
        h->sample_rate = sr;
        h->channels = ch;
        return 0;
    }
    copy_error(err_buf, err_len, @"CoreAudio Process Tap requires macOS 14.2+");
    return -10;
}

static int start_sck_fallback(MacSystemAudioHandle *h, char *err_buf, size_t err_len) {
    if (@available(macOS 13.0, *)) {
        if ([SCShareableContent class] == Nil) {
            copy_error(err_buf, err_len, @"ScreenCaptureKit 在当前系统不可用");
            return -20;
        }

        __block SCShareableContent *content = nil;
        __block NSError *content_err = nil;
        dispatch_semaphore_t sem = dispatch_semaphore_create(0);
        [SCShareableContent getShareableContentExcludingDesktopWindows:NO
                                                  onScreenWindowsOnly:NO
                                                    completionHandler:^(SCShareableContent *sc, NSError *err) {
            content = sc;
            content_err = err;
            dispatch_semaphore_signal(sem);
        }];
        dispatch_time_t timeout = dispatch_time(DISPATCH_TIME_NOW, (int64_t)(4 * NSEC_PER_SEC));
        if (dispatch_semaphore_wait(sem, timeout) != 0 || !content || content.displays.count == 0) {
            copy_error(err_buf, err_len, content_err ? [content_err localizedDescription] : @"获取屏幕音频源超时，请在系统设置授予录屏与系统音频权限");
            return -21;
        }

        SCDisplay *display = content.displays.firstObject;
        SCContentFilter *filter = [[SCContentFilter alloc] initWithDisplay:display excludingWindows:@[]];
        SCStreamConfiguration *cfg = [[SCStreamConfiguration alloc] init];
        cfg.capturesAudio = YES;
        cfg.excludesCurrentProcessAudio = YES;
        cfg.sampleRate = 48000;
        cfg.channelCount = 2;
        // Minimal video overhead for macOS 13-14.1 audio-only capture
        cfg.width = 2;
        cfg.height = 2;
        cfg.minimumFrameInterval = CMTimeMake(1, 1);

        StarSCKAudioDelegate *delegate = [[StarSCKAudioDelegate alloc] init];
        delegate.callback = h->callback;
        delegate.userData = h->user_data;

        SCStream *stream = [[SCStream alloc] initWithFilter:filter configuration:cfg delegate:delegate];
        dispatch_queue_t sq = dispatch_queue_create("com.starspectrum.sck.audio", DISPATCH_QUEUE_SERIAL);
        NSError *add_err = nil;
        if (![stream addStreamOutput:delegate type:SCStreamOutputTypeAudio sampleHandlerQueue:sq error:&add_err]) {
            copy_error(err_buf, err_len, add_err ? [add_err localizedDescription] : @"注册 ScreenCaptureKit 音频输出失败");
            return -22;
        }

        __block NSError *start_err = nil;
        dispatch_semaphore_t start_sem = dispatch_semaphore_create(0);
        [stream startCaptureWithCompletionHandler:^(NSError *err) {
            start_err = err;
            dispatch_semaphore_signal(start_sem);
        }];
        if (dispatch_semaphore_wait(start_sem, timeout) != 0 || start_err != nil) {
            copy_error(err_buf, err_len, start_err ? [start_err localizedDescription] : @"启动 ScreenCaptureKit 音频捕获失败");
            return -23;
        }

        h->using_tap = NO;
        h->sck_stream = (void *)CFBridgingRetain(stream);
        h->sck_delegate = (void *)CFBridgingRetain(delegate);
        h->sck_queue = sq;
        h->sample_rate = 48000.0;
        h->channels = 2;
        return 0;
    }
    copy_error(err_buf, err_len, @"系统音频内录需要 macOS 13.0 或更高版本");
    return -24;
}

MacSystemAudioHandle *macos_system_audio_start(
    AudioSampleCallback callback,
    void *user_data,
    uint32_t *out_sample_rate,
    int *out_backend,
    char *err_buf,
    size_t err_len
) {
    if (!callback) {
        copy_error(err_buf, err_len, @"无效的音频回调指针");
        return NULL;
    }

    MacSystemAudioHandle *h = (MacSystemAudioHandle *)calloc(1, sizeof(MacSystemAudioHandle));
    if (!h) {
        copy_error(err_buf, err_len, @"内存分配失败");
        return NULL;
    }
    h->tap_id = kAudioObjectUnknown;
    h->agg_device_id = kAudioObjectUnknown;
    h->callback = callback;
    h->user_data = user_data;
    h->sample_rate = 48000.0;

    int rc = start_process_tap(h, err_buf, err_len);
    if (rc == 0) {
        if (out_sample_rate) *out_sample_rate = (uint32_t)llround(h->sample_rate);
        if (out_backend) *out_backend = 1; // Process Tap
        return h;
    }

    // Fallback to ScreenCaptureKit ONLY when CoreAudio Process Tap is unavailable (macOS < 14.2).
    // Never trigger ScreenCaptureKit on macOS 14.2+ to avoid requesting a second Screen Recording permission.
    if (rc == -10) {
        char sck_err[256];
        memset(sck_err, 0, sizeof(sck_err));
        if (start_sck_fallback(h, sck_err, sizeof(sck_err)) == 0) {
            if (out_sample_rate) *out_sample_rate = (uint32_t)llround(h->sample_rate);
            if (out_backend) *out_backend = 2; // ScreenCaptureKit
            if (err_buf && err_len > 0) err_buf[0] = '\0';
            return h;
        }
        copy_error(err_buf, err_len, [NSString stringWithUTF8String:sck_err]);
    }

    free(h);
    return NULL;
}

void macos_configure_overlay_window(void *ns_window_ptr, BOOL click_through, BOOL always_on_top) {
    if (!ns_window_ptr) return;
    NSWindow *win = (__bridge NSWindow *)ns_window_ptr;
    void (^apply)(void) = ^{
        [win setIgnoresMouseEvents:click_through];
        [win setAcceptsMouseMovedEvents:!click_through];
        [win setLevel:always_on_top ? NSFloatingWindowLevel : NSNormalWindowLevel];
        [win setCollectionBehavior:NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorFullScreenAuxiliary];
        if (click_through && [win isKeyWindow]) {
            [win resignKeyWindow];
            [win orderFrontRegardless];
        }
    };
    if ([NSThread isMainThread]) {
        apply();
    } else {
        dispatch_async(dispatch_get_main_queue(), apply);
    }
}

void macos_system_audio_stop(MacSystemAudioHandle *handle) {
    if (!handle) return;

    if (handle->using_tap) {
        if (handle->agg_device_id != kAudioObjectUnknown && handle->io_proc_id != NULL) {
            AudioDeviceStop(handle->agg_device_id, handle->io_proc_id);
            AudioDeviceDestroyIOProcID(handle->agg_device_id, handle->io_proc_id);
        }
        if (handle->agg_device_id != kAudioObjectUnknown) {
            AudioHardwareDestroyAggregateDevice(handle->agg_device_id);
        }
        if (handle->tap_id != kAudioObjectUnknown) {
            if (@available(macOS 14.2, *)) {
                AudioHardwareDestroyProcessTap(handle->tap_id);
            }
        }
        handle->io_queue = nil;
    } else if (handle->sck_stream) {
        if (@available(macOS 13.0, *)) {
            SCStream *stream = (__bridge_transfer SCStream *)handle->sck_stream;
            dispatch_semaphore_t sem = dispatch_semaphore_create(0);
            [stream stopCaptureWithCompletionHandler:^(NSError *err) {
                (void)err;
                dispatch_semaphore_signal(sem);
            }];
            dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(2 * NSEC_PER_SEC)));
            if (handle->sck_delegate) {
                CFRelease(handle->sck_delegate);
                handle->sck_delegate = NULL;
            }
        }
        handle->sck_stream = NULL;
        handle->sck_queue = nil;
    }

    free(handle);
}
