idf_component_register(
  SRCS "main.cpp"
  INCLUDE_DIRS ""
  REQUIRES esp_wifi esp_websocket_client nvs_flash driver esp_lcd esp_lvgl_port ui_common)
