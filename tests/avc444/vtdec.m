// What VideoToolbox itself gives of the decode check's units, apart from any browser:
// the units decoded in a session asked for one pixel format, every picture written as
// planar Y, U, V, to set beside FFmpeg's decode of them.
//
//     clang -fobjc-arc -O1 -framework Foundation -framework VideoToolbox \
//       -framework CoreMedia -framework CoreVideo vtdec.m -o vtdec
//     ./vtdec units.bin 420f full.yuv      # full-range NV12, as Safari asks
//     ./vtdec units.bin 420v video.yuv     # video-range NV12, as Chrome asks
//     ./vtdec units.bin native native.yuv  # no format asked for
//     ffmpeg -f h264 -i <(the units' Annex B, one after another) -f rawvideo \
//       -pix_fmt yuvj420p ref.yuv
//
// On an M4, macOS 27.2: 420f and native are FFmpeg's samples exactly; 420v is
// converted to limited range with the chroma moved a quarter of a sample down
// (docs/rdp-client.md, 4:4:4 and the host's policy). serve.py's units-limited.bin,
// which says limited range, comes out exact as 420v and native.
#import <Foundation/Foundation.h>
#import <VideoToolbox/VideoToolbox.h>

static FILE *out;
static int frames;

static void emit(void *ctx, void *src, OSStatus status, VTDecodeInfoFlags info, CVImageBufferRef image,
                 CMTime pts, CMTime duration) {
    if (status != noErr || !image) { fprintf(stderr, "decode error %d\n", (int)status); return; }
    OSType f = CVPixelBufferGetPixelFormatType(image);
    if (frames == 0) {
        fprintf(stderr, "output %c%c%c%c %zux%zu planes %zu\n", (char)(f >> 24), (char)(f >> 16), (char)(f >> 8), (char)f,
                CVPixelBufferGetWidth(image), CVPixelBufferGetHeight(image), CVPixelBufferGetPlaneCount(image));
        CFDictionaryRef a = CVBufferCopyAttachments(image, kCVAttachmentMode_ShouldPropagate);
        if (a) { fprintf(stderr, "%s\n", [[(__bridge NSDictionary *)a description] UTF8String]); CFRelease(a); }
    }
    CVPixelBufferLockBaseAddress(image, kCVPixelBufferLock_ReadOnly);
    size_t w = CVPixelBufferGetWidth(image), h = CVPixelBufferGetHeight(image);
    const uint8_t *y = CVPixelBufferGetBaseAddressOfPlane(image, 0), *c = CVPixelBufferGetBaseAddressOfPlane(image, 1);
    size_t ys = CVPixelBufferGetBytesPerRowOfPlane(image, 0), cs = CVPixelBufferGetBytesPerRowOfPlane(image, 1);
    for (size_t r = 0; r < h; r++) fwrite(y + r * ys, 1, w, out);
    uint8_t *line = malloc(w / 2);
    for (int p = 0; p < 2; p++)
        for (size_t r = 0; r < h / 2; r++) {
            for (size_t x = 0; x < w / 2; x++) line[x] = c[r * cs + 2 * x + p];
            fwrite(line, 1, w / 2, out);
        }
    free(line);
    CVPixelBufferUnlockBaseAddress(image, kCVPixelBufferLock_ReadOnly);
    frames++;
}

int main(int argc, char **argv) {
    @autoreleasepool {
        NSData *raw = [NSData dataWithContentsOfFile:@(argv[1])];
        const uint8_t *b = raw.bytes;
        size_t n = raw.length, at = 0;
        out = fopen(argv[3], "wb");
        NSData *sps = nil, *pps = nil;
        CMVideoFormatDescriptionRef format = NULL;
        VTDecompressionSessionRef session = NULL;
        int unit = 0;
        while (at < n) {
            uint32_t len;
            memcpy(&len, b + at + 1, 4);
            const uint8_t *u = b + at + 5;
            at += 5 + len;
            NSMutableData *sample = [NSMutableData data];
            NSData *newSps = nil, *newPps = nil;
            size_t p = 0, start = SIZE_MAX;
            for (;; p++) {
                BOOL code = p + 3 <= len && u[p] == 0 && u[p + 1] == 0 && u[p + 2] == 1;
                if (code || p >= len) {
                    if (start != SIZE_MAX) {
                        size_t end = p;
                        if (code) while (end > start && u[end - 1] == 0) end--;
                        int type = u[start] & 0x1f;
                        NSData *nal = [NSData dataWithBytes:u + start length:end - start];
                        if (type == 7) newSps = nal;
                        else if (type == 8) newPps = nal;
                        else if (type == 1 || type == 5) {
                            uint32_t be = CFSwapInt32HostToBig((uint32_t)nal.length);
                            [sample appendBytes:&be length:4];
                            [sample appendData:nal];
                        }
                    }
                    if (p >= len) break;
                    start = p + 3;
                    p += 2;
                }
            }
            if (newPps && pps && !newSps && ![newPps isEqual:pps]) fprintf(stderr, "unit %d: PPS changed\n", unit);
            if (newSps && sps && ![newSps isEqual:sps]) fprintf(stderr, "unit %d: SPS changed\n", unit);
            if (!session) {
                sps = newSps; pps = newPps;
                const uint8_t *sets[2] = { sps.bytes, pps.bytes };
                size_t sizes[2] = { sps.length, pps.length };
                OSStatus s = CMVideoFormatDescriptionCreateFromH264ParameterSets(NULL, 2, sets, sizes, 4, &format);
                if (s) { fprintf(stderr, "format %d\n", (int)s); return 1; }
                fprintf(stderr, "format extensions: %s\n", [[(__bridge NSDictionary *)CMFormatDescriptionGetExtensions(format) description] UTF8String]);
                NSMutableDictionary *dest = [NSMutableDictionary dictionary];
                if (strcmp(argv[2], "native")) {
                    const char *c = argv[2];
                    dest[(id)kCVPixelBufferPixelFormatTypeKey] = @((uint32_t)c[0] << 24 | (uint32_t)c[1] << 16 | (uint32_t)c[2] << 8 | (uint32_t)c[3]);
                }
                VTDecompressionOutputCallbackRecord cb = { emit, NULL };
                s = VTDecompressionSessionCreate(NULL, format, NULL, dest.count ? (__bridge CFDictionaryRef)dest : NULL, &cb, &session);
                if (s) { fprintf(stderr, "session %d\n", (int)s); return 1; }
                CFBooleanRef hw = NULL;
                VTSessionCopyProperty(session, kVTDecompressionPropertyKey_UsingHardwareAcceleratedVideoDecoder, NULL, &hw);
                fprintf(stderr, "hardware decoder: %s\n", hw == kCFBooleanTrue ? "yes" : "no");
            }
            CMBlockBufferRef block = NULL;
            CMBlockBufferCreateWithMemoryBlock(NULL, (void *)sample.bytes, sample.length, kCFAllocatorNull, NULL, 0, sample.length, 0, &block);
            CMSampleBufferRef sb = NULL;
            size_t size = sample.length;
            CMSampleTimingInfo timing = { kCMTimeInvalid, CMTimeMake(unit, 60), kCMTimeInvalid };
            CMSampleBufferCreateReady(NULL, block, format, 1, 1, &timing, 1, &size, &sb);
            OSStatus s = VTDecompressionSessionDecodeFrame(session, sb, 0, NULL, NULL);
            if (s) fprintf(stderr, "unit %d: decode %d\n", unit, (int)s);
            CFRelease(sb);
            CFRelease(block);
            unit++;
        }
        VTDecompressionSessionWaitForAsynchronousFrames(session);
        fclose(out);
        fprintf(stderr, "%d units, %d pictures\n", unit, frames);
    }
    return 0;
}
