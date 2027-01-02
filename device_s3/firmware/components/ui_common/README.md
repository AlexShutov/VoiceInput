# ui_common (host-testable C++17 core)

Shared UI/state logic for both puck boards (LCD 1.85B and AMOLED 1.75C). No ESP-IDF headers
are included here so the same sources build on the host with CMake/g++.

## Host tests

```
cmake -S device_s3/firmware/tests/ui_host -B /tmp/vi_ui_host && cmake --build /tmp/vi_ui_host && /tmp/vi_ui_host/vi_ui_host_tests
```

or directly:

```
c++ -std=c++17 -I device_s3/firmware/components/ui_common/include \
  device_s3/firmware/components/ui_common/theme.cpp \
  device_s3/firmware/components/ui_common/teleprompter_model.cpp \
  device_s3/firmware/components/ui_common/device_state.cpp \
  device_s3/firmware/tests/ui_host/test_ui_common.cpp -o /tmp/vi_ui_host_tests && /tmp/vi_ui_host_tests
```

Covered contracts: WCAG theme palette (Q-21), enrollment teleprompter rules (VL-7/Q-24),
lock/archive revision precedence (VL-5/Q-10), archive clear-by-epoch (Q-20/VL-74),
button gesture wire semantics (Q-02/PUCK-02). ESP-IDF build for real boards remains a
manual/hardware step (no toolchain/board attached in background run); see PROGRESS_BACKGROUND.md.
