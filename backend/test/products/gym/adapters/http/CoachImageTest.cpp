#include "products/gym/adapters/http/CoachImage.h"
#include "test/testing.h"

#include <drogon/utils/Utilities.h>
#include <zlib.h>

#include <string>

using namespace wm::gym;

TEST(coach_picture_decode_rejects_truncation_wrong_format_and_large_dimensions) {
  const auto png = drogon::utils::base64Decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGNoaGgAAAMEAYFL09IQAAAAAElFTkSuQmCC");
  CHECK(validCoachImage("image/png", png));
  CHECK_FALSE(validCoachImage("image/jpeg", png));
  CHECK_FALSE(validCoachImage("image/gif", png));
  CHECK_FALSE(validCoachImage("image/png", png.substr(0, png.size() - 1)));
  CHECK_FALSE(validCoachImage("image/png", std::string(kMaxCoachImageBytes + 1, 'x')));
  auto wide = png;
  wide[18] = 0x10;
  wide[19] = 0x01;
  const auto headerCrc = crc32(0, reinterpret_cast<const Bytef*>(wide.data() + 12), 17);
  for (unsigned index = 0; index < 4; ++index) wide[29 + index] = static_cast<char>(headerCrc >> (24 - index * 8));
  CHECK_FALSE(validCoachImage("image/png", wide));
  auto corrupt = png;
  corrupt.replace(41, 6, "broken");
  const auto dataLength = corrupt.size() - 57;
  const auto dataCrc = crc32(0, reinterpret_cast<const Bytef*>(corrupt.data() + 37), dataLength + 4);
  for (unsigned index = 0; index < 4; ++index) corrupt[41 + dataLength + index] = static_cast<char>(dataCrc >> (24 - index * 8));
  CHECK_FALSE(validCoachImage("image/png", corrupt));
}

TEST(coach_jpeg_decode_checks_pixels_and_refuses_truncated_data) {
  const auto jpeg = drogon::utils::base64Decode("/9j/4AAQSkZJRgABAQAASABIAAD/4QBMRXhpZgAATU0AKgAAAAgAAYdpAAQAAAABAAAAGgAAAAAAA6ABAAMAAAABAAEAAKACAAQAAAABAAAACKADAAQAAAABAAAACAAAAAD/7QA4UGhvdG9zaG9wIDMuMAA4QklNBAQAAAAAAAA4QklNBCUAAAAAABDUHYzZjwCyBOmACZjs+EJ+/8AAEQgACAAIAwEiAAIRAQMRAf/EAB8AAAEFAQEBAQEBAAAAAAAAAAABAgMEBQYHCAkKC//EALUQAAIBAwMCBAMFBQQEAAABfQECAwAEEQUSITFBBhNRYQcicRQygZGhCCNCscEVUtHwJDNicoIJChYXGBkaJSYnKCkqNDU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6g4SFhoeIiYqSk5SVlpeYmZqio6Slpqeoqaqys7S1tre4ubrCw8TFxsfIycrS09TV1tfY2drh4uPk5ebn6Onq8fLz9PX29/j5+v/EAB8BAAMBAQEBAQEBAQEAAAAAAAABAgMEBQYHCAkKC//EALURAAIBAgQEAwQHBQQEAAECdwABAgMRBAUhMQYSQVEHYXETIjKBCBRCkaGxwQkjM1LwFWJy0QoWJDThJfEXGBkaJicoKSo1Njc4OTpDREVGR0hJSlNUVVZXWFlaY2RlZmdoaWpzdHV2d3h5eoKDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uLj5OXm5+jp6vLz9PX29/j5+v/bAEMAAgICAgICAwICAwUDAwMFBgUFBQUGCAYGBgYGCAoICAgICAgKCgoKCgoKCgwMDAwMDA4ODg4ODw8PDw8PDw8PD//bAEMBAgICBAQEBwQEBxALCQsQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEP/dAAQAAf/aAAwDAQACEQMRAD8AKKKKAP/Z");
  CHECK(validCoachImage("image/jpeg", jpeg));
  CHECK_FALSE(validCoachImage("image/jpeg", jpeg.substr(0, jpeg.size() - 2)));
  auto corrupt = jpeg;
  corrupt.erase(8, jpeg.size() / 2);
  CHECK_FALSE(validCoachImage("image/jpeg", corrupt));
}
