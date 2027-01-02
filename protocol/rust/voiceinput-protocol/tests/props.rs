use proptest::prelude::*;
use voiceinput_protocol::Validate;
use voiceinput_protocol::audio::*;
use voiceinput_protocol::msg::*;
use voiceinput_protocol::{AUDIO_HEADER_LEN, SAMPLE_RATE_HZ, SAMPLES_PER_FRAME};

proptest! {
    #[test]
    fn header_codec_roundtrip(
        channels in prop::sample::select(vec![1u8, 2u8]),
        flags in any::<u8>(),
        seq in any::<u32>(),
        first_sample in any::<u64>(),
    ) {
        let h = AudioFrameHeader::new(channels, flags, seq, first_sample);
        let enc = h.encode();
        prop_assert_eq!(enc.len(), AUDIO_HEADER_LEN);
        let dec = AudioFrameHeader::decode(&enc).unwrap();
        prop_assert_eq!(dec, h);
        prop_assert_eq!(h.unknown_flags(), flags & !KNOWN_FLAGS);
    }

    #[test]
    fn frame_codec_roundtrip(
        channels in prop::sample::select(vec![1u8, 2u8]),
        flags in any::<u8>(),
        seq in any::<u32>(),
        first_sample in any::<u64>(),
        samples in prop::collection::vec(any::<i16>(), SAMPLES_PER_FRAME * 2),
    ) {
        let channels_u = channels as usize;
        let pcm: Vec<i16> = samples[..SAMPLES_PER_FRAME * channels_u].to_vec();
        let h = AudioFrameHeader::new(channels, flags, seq, first_sample);
        let bytes = encode_frame(&h, &pcm);
        prop_assert_eq!(bytes.len(), 20 + SAMPLES_PER_FRAME * channels_u * 2);
        let (dh, dpcm) = decode_frame(&bytes).unwrap();
        prop_assert_eq!(dh, h);
        prop_assert_eq!(dpcm, pcm);
    }

    #[test]
    fn frame_conversion_bounds(values in prop::collection::vec(-1.0f32..=1.0f32, 1..320)) {
        let pcm = f32_to_s16le(&values);
        let back = s16le_to_f32(&pcm);
        prop_assert_eq!(pcm.len(), values.len());
        for (a, b) in values.iter().zip(back.iter()) {
            prop_assert!((a - b).abs() <= 1.0 / 16384.0, "a={a}, b={b}");
        }
    }

    #[test]
    fn frame_conversion_clamps(values in prop::collection::vec(any::<f32>(), 1..64)) {
        let pcm = f32_to_s16le(&values);
        for s in &pcm {
            prop_assert!((-32768..=32767).contains(s));
        }
    }

    #[test]
    fn activity_validation_never_panics(idle in any::<u32>(), last in prop::option::of("[a-z]{1,10}")) {
        let a = ActivityPayload { idle_ms: idle, last_input: last.clone(), screen_locked: None, on_ac_power: None };
        let _ = a.validate();
        if let Some(s) = last {
            if ["keyboard","mouse","trackpad","touch","other","none"].contains(&s.as_str()) {
                prop_assert!(a.validate().is_ok());
            } else {
                prop_assert!(a.validate().is_err());
            }
        }
    }

    #[test]
    fn audio_begin_validation_matrix(
        channels in 0u8..4,
        rate in prop::sample::select(vec![8000u32, 16000, 48000]),
        frame_ms in prop::sample::select(vec![10u16, 20, 40]),
        pre_roll in prop::option::of(0u32..3000),
    ) {
        let p = AudioBeginPayload {
            stream_id: "a1b2c3d4-1111-4222-8333-444455556666".into(),
            activation: Activation::Button,
            started_reason: Some(StartedReason::Button),
            channels,
            sample_rate: rate,
            frame_ms,
            pre_roll_ms: pre_roll,
            resume_of_stream_id: None,
            language_hint: Some("ru".into()),
            input_device: None,
            session_id: None,
        };
        let expected_ok = matches!(channels, 1 | 2)
            && rate == SAMPLE_RATE_HZ
            && frame_ms == 20
            && pre_roll.is_none_or(|v| v <= 2000);
        prop_assert_eq!(p.validate().is_ok(), expected_ok);
    }
}
