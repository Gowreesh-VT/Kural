// The code that runs on the real-time audio thread. It never blocks, allocates or takes a lock.
#pragma once
#include <CoreAudio/CoreAudio.h>
#include <CoreFoundation/CoreFoundation.h>
#include <stdbool.h>
#include <stdint.h>

CF_ASSUME_NONNULL_BEGIN

// From engine/kural-ring.
typedef struct {
  uint64_t time;
  uintptr_t samples;
} KuralBlock;

typedef struct KuralReader KuralReader;

KuralReader *kural_reader_new(double sample_rate);
// Only after the device has stopped calling kural_reader_io.
void kural_reader_free(KuralReader *reader);

// An AudioDeviceIOProc. `client` is a KuralReader. Mixes the input buffers to mono.
OSStatus kural_reader_io(AudioObjectID device, const AudioTimeStamp *now, const AudioBufferList *input,
                         const AudioTimeStamp *input_time, AudioBufferList *output, const AudioTimeStamp *output_time,
                         void *_Nullable client);

// One normal thread only. `block.time` is when its last sample was captured, in ticks of a clock
// that keeps counting during sleep (mach_continuous_time).
bool kural_reader_pop(KuralReader *reader, float *out, uintptr_t capacity, KuralBlock *block);
uint64_t kural_reader_dropped(const KuralReader *reader);

enum { KURAL_READER_BLOCK = 4096 };

CF_ASSUME_NONNULL_END
