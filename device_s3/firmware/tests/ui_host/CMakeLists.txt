cmake_minimum_required(VERSION 3.16)
project(vi_ui_host_tests CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
add_executable(vi_ui_host_tests
  test_ui_common.cpp
  ../../components/ui_common/theme.cpp
  ../../components/ui_common/teleprompter_model.cpp
  ../../components/ui_common/device_state.cpp)
target_include_directories(vi_ui_host_tests PRIVATE ../../components/ui_common/include)
