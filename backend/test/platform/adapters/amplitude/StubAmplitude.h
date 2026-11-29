#pragma once

#include <arpa/inet.h>
#include <json/json.h>
#include <netinet/in.h>
#include <poll.h>
#include <sys/socket.h>
#include <unistd.h>

#include <algorithm>
#include <cctype>
#include <chrono>
#include <condition_variable>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <string>
#include <thread>
#include <utility>
#include <vector>

namespace wm::test {

// Loopback HTTP stub for AmplitudeClient tests: serves each canned reply in order (an empty reply closes the socket
// after reading the request, simulating a lost response after Amplitude ingested the batch) and records every body.
class StubAmplitude {
public:
  explicit StubAmplitude(std::vector<std::string> replies) : listener_(::socket(AF_INET, SOCK_STREAM, 0)) {
    sockaddr_in address{};
    address.sin_family = AF_INET;
    address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (listener_ < 0 || ::bind(listener_, reinterpret_cast<const sockaddr*>(&address), sizeof address) != 0 ||
        ::listen(listener_, 8) != 0)
      throw std::runtime_error("stub amplitude could not listen");
    socklen_t size = sizeof address;
    ::getsockname(listener_, reinterpret_cast<sockaddr*>(&address), &size);
    port_ = ntohs(address.sin_port);
    server_ = std::thread([this, replies = std::move(replies)] {
      for (const std::string& reply : replies) {
        pollfd waiting{listener_, POLLIN, 0};
        if (::poll(&waiting, 1, 5'000) != 1) return;
        const int peer = ::accept(listener_, nullptr, nullptr);
        if (peer < 0) return;
        std::string request;
        char buffer[4096];
        while (request.find("\r\n\r\n") == std::string::npos || request.size() < headEnd(request) + bodyLength(request)) {
          const ssize_t n = ::recv(peer, buffer, sizeof buffer, 0);
          if (n <= 0) break;
          request.append(buffer, static_cast<std::size_t>(n));
        }
        if (request.find("\r\n\r\n") != std::string::npos) {
          std::lock_guard lock{mutex_};
          bodies_.push_back(request.substr(headEnd(request)));
          received_.notify_all();
        }
        if (!reply.empty()) ::send(peer, reply.data(), reply.size(), 0);
        ::close(peer);
      }
    });
  }

  ~StubAmplitude() {
    if (server_.joinable()) server_.join();
    if (listener_ >= 0) ::close(listener_);
  }

  std::string url() const { return "http://127.0.0.1:" + std::to_string(port_); }

  bool waitForCount(std::size_t expected, std::chrono::milliseconds timeout = std::chrono::seconds(5)) {
    std::unique_lock lock{mutex_};
    return received_.wait_for(lock, timeout, [&] { return bodies_.size() >= expected; });
  }

  std::vector<std::string> bodies() {
    if (server_.joinable()) server_.join();
    std::lock_guard lock{mutex_};
    return bodies_;
  }

  static std::string reply(int status, const std::string& body = R"({"code":200})") {
    return "HTTP/1.1 " + std::to_string(status) + " Stub\r\nContent-Type: application/json\r\nContent-Length: " +
           std::to_string(body.size()) + "\r\nConnection: close\r\n\r\n" + body;
  }

  static Json::Value parseJson(const std::string& text) {
    Json::CharReaderBuilder builder;
    std::unique_ptr<Json::CharReader> reader(builder.newCharReader());
    Json::Value out;
    std::string errors;
    if (!reader->parse(text.data(), text.data() + text.size(), &out, &errors))
      throw std::runtime_error("invalid json: " + errors);
    return out;
  }

private:
  static std::size_t headEnd(const std::string& request) { return request.find("\r\n\r\n") + 4; }
  static std::size_t bodyLength(const std::string& request) {
    std::string head = request.substr(0, headEnd(request));
    std::transform(head.begin(), head.end(), head.begin(), [](unsigned char c) { return std::tolower(c); });
    const std::size_t field = head.find("\r\ncontent-length:");
    return field == std::string::npos ? 0 : std::stoul(head.substr(field + 17));
  }

  int listener_ = -1;
  int port_ = 0;
  std::mutex mutex_;
  std::condition_variable received_;
  std::vector<std::string> bodies_;
  std::thread server_;
};

}
