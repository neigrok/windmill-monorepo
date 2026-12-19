#pragma once

#include "platform/adapters/json/JsonText.h"

#include <arpa/inet.h>
#include <netinet/in.h>
#include <poll.h>
#include <sys/socket.h>
#include <unistd.h>

#include <algorithm>
#include <atomic>
#include <cctype>
#include <optional>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

namespace wm {

// A service's internal listener on loopback at a port the OS picks: each connection it accepts is answered with the
// next scripted reply and closed, and each request is kept whole. A reply of none is a door that never answers: the
// connection stays open until the client gives up on it. A connection that never comes is given up after 15 s.
class PlayedDoor {
public:
  struct Request {
    std::string head;  // the request line and its field lines, the field names lowered
    std::string body;
  };

  explicit PlayedDoor(std::vector<std::optional<std::string>> replies) : listener_(::socket(AF_INET, SOCK_STREAM, 0)) {
    sockaddr_in address{};
    address.sin_family = AF_INET;
    address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    socklen_t size = sizeof address;
    if (listener_ < 0 || ::bind(listener_, reinterpret_cast<const sockaddr*>(&address), sizeof address) != 0 ||
        ::getsockname(listener_, reinterpret_cast<sockaddr*>(&address), &size) != 0 || ::listen(listener_, 4) != 0)
      throw std::runtime_error("the played door could not listen");
    port_ = ntohs(address.sin_port);
    server_ = std::thread([this, replies = std::move(replies)] {
      for (const std::optional<std::string>& reply : replies) {
        pollfd waiting{listener_, POLLIN, 0};
        if (::poll(&waiting, 1, 15'000) != 1) return;
        const int peer = ::accept(listener_, nullptr, nullptr);
        if (peer < 0) return;
        ++accepted_;
        requests_.push_back(read(peer));
        if (reply) {
          ::send(peer, reply->data(), reply->size(), 0);
        } else {
          pollfd closing{peer, POLLIN, 0};
          ::poll(&closing, 1, 15'000);
        }
        ::close(peer);
      }
    });
  }

  ~PlayedDoor() {
    if (server_.joinable()) server_.join();
    ::close(listener_);
  }

  std::string url() const { return "http://127.0.0.1:" + std::to_string(port_); }
  int accepted() const { return accepted_.load(); }

  std::vector<Request> requests() {
    if (server_.joinable()) server_.join();
    return requests_;
  }

  static std::string reply(int status, const Json::Value& body) {
    const std::string text = dump(body);
    return "HTTP/1.1 " + std::to_string(status) + " Played\r\nContent-Type: application/json\r\nContent-Length: " +
           std::to_string(text.size()) + "\r\nConnection: close\r\n\r\n" + text;
  }

  static std::string raw(int status, const std::string& body) {
    return "HTTP/1.1 " + std::to_string(status) + " Played\r\nContent-Length: " + std::to_string(body.size()) +
           "\r\nConnection: close\r\n\r\n" + body;
  }

private:
  // Through the end of the body its Content-Length names.
  static Request read(int peer) {
    std::string bytes;
    char buffer[4096];
    for (;;) {
      const auto headEnd = bytes.find("\r\n\r\n");
      if (headEnd != std::string::npos) {
        std::string head = bytes.substr(0, headEnd);
        std::transform(head.begin(), head.end(), head.begin(), [](unsigned char c) { return std::tolower(c); });
        const auto field = head.find("\r\ncontent-length:");
        const std::size_t length = field == std::string::npos ? 0 : std::stoul(head.substr(field + 17));
        if (bytes.size() >= headEnd + 4 + length) return {head, bytes.substr(headEnd + 4, length)};
      }
      const ssize_t got = ::recv(peer, buffer, sizeof buffer, 0);
      if (got <= 0) return {bytes, ""};
      bytes.append(buffer, static_cast<std::size_t>(got));
    }
  }

  int listener_;
  int port_ = 0;
  std::atomic<int> accepted_{0};
  std::thread server_;
  std::vector<Request> requests_;
};

}
