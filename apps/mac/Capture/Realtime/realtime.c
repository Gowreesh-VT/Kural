#include "realtime.h"

#include <mach/mach_time.h>
#include <stdlib.h>

typedef struct Ring Ring;
Ring *kural_ring_new(void);
void kural_ring_free(Ring *ring);
bool kural_ring_push(const Ring *ring, uint64_t time, const float *samples, uintptr_t count);
bool kural_ring_pop(const Ring *ring, float *out, uintptr_t capacity, KuralBlock *block);
uint64_t kural_ring_dropped(const Ring *ring);

struct KuralReader {
  Ring *ring;
  double ticks_per_sample;
  float mono[KURAL_READER_BLOCK];
};

KuralReader *kural_reader_new(double sample_rate) {
  KuralReader *reader = calloc(1, sizeof *reader);
  mach_timebase_info_data_t base;
  mach_timebase_info(&base);
  reader->ticks_per_sample = 1e9 / sample_rate * base.denom / base.numer;
  reader->ring = kural_ring_new();
  return reader;
}

void kural_reader_free(KuralReader *reader) {
  kural_ring_free(reader->ring);
  free(reader);
}

OSStatus kural_reader_io(AudioObjectID device, const AudioTimeStamp *now, const AudioBufferList *input,
                         const AudioTimeStamp *input_time, AudioBufferList *output, const AudioTimeStamp *output_time,
                         void *client) {
  KuralReader *reader = client;
  if (input == NULL || input->mNumberBuffers == 0) return noErr;
  uint32_t total_channels = 0;
  uint32_t frames = 0;
  for (uint32_t b = 0; b < input->mNumberBuffers; b++) {
    const AudioBuffer *buffer = &input->mBuffers[b];
    if (buffer->mData == NULL || buffer->mNumberChannels == 0) continue;
    uint32_t buffer_frames = buffer->mDataByteSize / (buffer->mNumberChannels * sizeof(float));
    if (buffer_frames == 0) continue;
    if (total_channels == 0 || buffer_frames < frames) frames = buffer_frames;
    total_channels += buffer->mNumberChannels;
  }
  if (total_channels == 0 || frames == 0) return noErr;

  // Audio times stop during sleep. Move them to the clock that doesn't.
  uint64_t absolute = mach_absolute_time();
  uint64_t slept = mach_continuous_time() - absolute;
  bool timed = input_time != NULL && (input_time->mFlags & kAudioTimeStampHostTimeValid) != 0;
  double length = frames * reader->ticks_per_sample;
  double start = (double)(timed ? input_time->mHostTime : absolute - (uint64_t)length);

  for (uint32_t done = 0; done < frames;) {
    uint32_t count = frames - done < KURAL_READER_BLOCK ? frames - done : KURAL_READER_BLOCK;
    for (uint32_t i = 0; i < count; i++) {
      float sum = 0;
      for (uint32_t b = 0; b < input->mNumberBuffers; b++) {
        const AudioBuffer *buffer = &input->mBuffers[b];
        const float *samples = buffer->mData;
        uint32_t channels = buffer->mNumberChannels;
        if (samples == NULL || channels == 0) continue;
        if (buffer->mDataByteSize / (channels * sizeof(float)) < frames) continue;
        for (uint32_t c = 0; c < channels; c++) sum += samples[(done + i) * channels + c];
      }
      reader->mono[i] = sum / total_channels;
    }
    done += count;
    kural_ring_push(reader->ring, (uint64_t)(start + done * reader->ticks_per_sample) + slept, reader->mono, count);
  }
  return noErr;
}

bool kural_reader_pop(KuralReader *reader, float *out, uintptr_t capacity, KuralBlock *block) {
  return kural_ring_pop(reader->ring, out, capacity, block);
}

uint64_t kural_reader_dropped(const KuralReader *reader) { return kural_ring_dropped(reader->ring); }
