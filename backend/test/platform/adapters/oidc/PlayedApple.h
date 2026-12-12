#pragma once

#include <drogon/utils/Utilities.h>
#include <json/json.h>
#include <openssl/ec.h>
#include <openssl/evp.h>
#include <openssl/obj_mac.h>
#include <openssl/pem.h>

#include <arpa/inet.h>
#include <netinet/in.h>
#include <poll.h>
#include <sys/socket.h>
#include <unistd.h>

#include <algorithm>
#include <cctype>
#include <map>
#include <memory>
#include <stdexcept>
#include <string>
#include <thread>
#include <utility>
#include <vector>

namespace wm::test {

// Apple's /auth endpoints, played on 127.0.0.1 at a port the OS picks. It starts down — the port held, nobody
// listening — so a call is refused as an unreachable Apple's is. `answer` brings it up: each connection answered with
// the next canned reply and closed, each request's bytes kept. A connection that never comes is given up after 5 s.
class PlayedApple {
public:
  PlayedApple() : listener_(::socket(AF_INET, SOCK_STREAM, 0)) {
    sockaddr_in address{};
    address.sin_family = AF_INET;
    address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (::bind(listener_, reinterpret_cast<const sockaddr*>(&address), sizeof address) != 0)
      throw std::runtime_error("the played Apple could not bind");
    socklen_t size = sizeof address;
    ::getsockname(listener_, reinterpret_cast<sockaddr*>(&address), &size);
    port_ = ntohs(address.sin_port);
  }
  ~PlayedApple() {
    if (server_.joinable()) server_.join();
    ::close(listener_);
  }

  std::string origin() const { return "http://127.0.0.1:" + std::to_string(port_); }

  void answer(std::vector<std::string> replies) {
    if (server_.joinable()) server_.join();
    if (!listening_ && ::listen(listener_, 4) != 0) throw std::runtime_error("the played Apple could not listen");
    listening_ = true;
    server_ = std::thread([this, replies = std::move(replies)] {
      for (const std::string& reply : replies) {
        pollfd waiting{listener_, POLLIN, 0};
        if (::poll(&waiting, 1, 5'000) != 1) return;
        const int peer = ::accept(listener_, nullptr, nullptr);
        std::string request;
        char buffer[4096];
        while (request.find("\r\n\r\n") == std::string::npos || request.size() < headEnd(request) + bodyLength(request)) {
          const ssize_t read = ::recv(peer, buffer, sizeof buffer, 0);
          if (read <= 0) break;
          request.append(buffer, static_cast<std::size_t>(read));
        }
        requests_.push_back(request);
        ::send(peer, reply.data(), reply.size(), 0);
        ::close(peer);
      }
    });
  }

  // Every request taken so far, once the replies given are spent or given up.
  std::vector<std::string> requests() {
    if (server_.joinable()) server_.join();
    return requests_;
  }

  static std::string reply(int status, const std::string& body) {
    return "HTTP/1.1 " + std::to_string(status) + " Played\r\nContent-Type: application/json\r\nContent-Length: " +
           std::to_string(body.size()) + "\r\nConnection: close\r\n\r\n" + body;
  }

  // A request's path and its form body's fields, decoded.
  static std::string path(const std::string& request) {
    const std::size_t from = request.find(' ') + 1;
    return request.substr(from, request.find(' ', from) - from);
  }
  static std::map<std::string, std::string> form(const std::string& request) {
    std::map<std::string, std::string> fields;
    const std::string body = request.substr(headEnd(request));
    for (std::size_t at = 0; at <= body.size();) {
      const std::size_t end = std::min(body.find('&', at), body.size());
      const std::string pair = body.substr(at, end - at);
      const std::size_t equals = pair.find('=');
      if (equals != std::string::npos)
        fields[drogon::utils::urlDecode(pair.substr(0, equals))] = drogon::utils::urlDecode(pair.substr(equals + 1));
      at = end + 1;
    }
    return fields;
  }

  // An id_token as Apple's token endpoint returns it, unsigned: the client reads it over Apple's TLS, never verifies it.
  static std::string idToken(const Json::Value& claims) {
    Json::StreamWriterBuilder writer;
    writer["indentation"] = "";
    const auto segment = [&](const Json::Value& value) {
      const std::string text = Json::writeString(writer, value);
      return drogon::utils::base64Encode(reinterpret_cast<const unsigned char*>(text.data()), text.size(), true, false);
    };
    Json::Value header(Json::objectValue);
    header["alg"] = "RS256";
    return segment(header) + "." + segment(claims) + ".c2lnbmF0dXJl";
  }

private:
  static std::size_t headEnd(const std::string& request) { return request.find("\r\n\r\n") + 4; }
  static std::size_t bodyLength(const std::string& request) {
    std::string head = request.substr(0, headEnd(request));
    std::transform(head.begin(), head.end(), head.begin(), [](unsigned char c) { return std::tolower(c); });
    const std::size_t field = head.find("\r\ncontent-length:");
    return field == std::string::npos ? 0 : std::stoul(head.substr(field + 17));
  }

  int listener_;
  int port_ = 0;
  bool listening_ = false;
  std::thread server_;
  std::vector<std::string> requests_;
};

// A fresh key on `curve` as a .p8's PKCS#8 PEM: on P-256, the shape of a Sign in with Apple key.
inline std::string playedAppleKeyPem(int curve = NID_X9_62_prime256v1) {
  const std::unique_ptr<EVP_PKEY_CTX, decltype(&EVP_PKEY_CTX_free)> context(EVP_PKEY_CTX_new_id(EVP_PKEY_EC, nullptr),
                                                                            &EVP_PKEY_CTX_free);
  EVP_PKEY* generated = nullptr;
  if (!context || EVP_PKEY_keygen_init(context.get()) != 1 ||
      EVP_PKEY_CTX_set_ec_paramgen_curve_nid(context.get(), curve) != 1 ||
      EVP_PKEY_keygen(context.get(), &generated) != 1)
    throw std::runtime_error("no key on the curve asked for");
  const std::unique_ptr<EVP_PKEY, decltype(&EVP_PKEY_free)> key(generated, &EVP_PKEY_free);
  const std::unique_ptr<BIO, decltype(&BIO_free)> bio(BIO_new(BIO_s_mem()), &BIO_free);
  PEM_write_bio_PrivateKey(bio.get(), key.get(), nullptr, nullptr, 0, nullptr, nullptr);
  char* bytes = nullptr;
  const long length = BIO_get_mem_data(bio.get(), &bytes);
  return std::string(bytes, static_cast<std::size_t>(length));
}

}
