#pragma once

namespace gateway {

class TokenBucket {
public:
    explicit TokenBucket(int capacity);
    void refill(int amount);
    bool try_consume(int cost);
    int tokens() const { return tokens_; }

private:
    int capacity_;
    int tokens_;
};

} // namespace gateway
