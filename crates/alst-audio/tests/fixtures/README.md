`tones.*`: 1 s of a 200 Hz sine then 1 s of an 800 Hz sine, mono, 22.05 kHz, made on macOS from a generated WAV:

    afconvert -f m4af -d aac -b 48000 tones.wav tones.m4a     # AAC in MP4
    afconvert -f flac -d flac tones.wav tones.flac            # FLAC
    afconvert -f m4af -d alac tones.wav tones-alac.m4a        # ALAC in MP4
