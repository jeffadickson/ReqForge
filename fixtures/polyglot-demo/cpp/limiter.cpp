#include "limiter.hpp"
#include <algorithm>

namespace gateway {

TokenBucket::TokenBucket(int capacity)
    : capacity_(capacity), tokens_(capacity) {}

void TokenBucket::refill(int amount) {
    tokens_ = std::min(capacity_, tokens_ + amount);
}

// @req[impl DEMO-CPP-001@v1]
bool TokenBucket::try_consume(int cost) {
    if (cost <= 0 || cost > tokens_) {
        return false;
    }
    tokens_ -= cost;
    return true;
}

} // namespace gateway
