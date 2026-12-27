use eventindex_shared::types::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Full probability (`1.0`) expressed in the engine's integer price units (cents).
pub const FULL_PROBABILITY_CENTS: u64 = 100;

/// Integer-cent bounds identifying one interval-claim market in a surface ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct IntervalBound {
    pub lower_bound_cents: i64,
    pub upper_bound_cents: i64,
}

/// Identifier for one edge-strike market in a surface ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EdgeStrikeKey {
    pub threshold_cents: i64,
    pub direction: StrikeDirection,
}

/// Type of cross-market arbitrage violation between an edge strike and its matching intervals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LadderArbitrageKind {
    /// Edge strike best bid exceeds the summed best asks of its matching intervals.
    BidAboveIntervalAsks,
    /// Edge strike best ask is below the summed best bids of its matching intervals.
    AskBelowIntervalBids,
}

/// One detected edge-strike arbitrage violation against its matching intervals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeStrikeViolation {
    pub strike: EdgeStrikeKey,
    pub kind: LadderArbitrageKind,
    pub strike_price_cents: u64,
    pub interval_sum_cents: u64,
}

/// Coherence report for a surface's interval-claim ladder and edge-strike books.
///
/// All prices and sums operate in the engine's integer price units (cents, where
/// [`FULL_PROBABILITY_CENTS`] = `100` corresponds to probability `1.0`) to avoid
/// floating-point drift. Empty book sides are reported as missing data (`None`),
/// never as zero prices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LadderCoherence {
    /// Sorted, deduplicated interval markets supplied by the caller.
    pub expected_intervals: Vec<IntervalBound>,
    /// Expected intervals that are absent from the book or missing a bid or ask.
    pub missing_intervals: Vec<IntervalBound>,
    /// True when the expected ladder is non-empty and every interval has both a bid and an ask.
    pub is_complete: bool,
    /// Sum of best bids across expected intervals when all have bids.
    pub sum_best_bids_cents: Option<u64>,
    /// Sum of best asks across expected intervals when all have asks.
    pub sum_best_asks_cents: Option<u64>,
    /// Sum of interval mid-prices (`(sum_bids + sum_asks) / 2.0`) when `is_complete` is true.
    pub sum_mids_cents: Option<f64>,
    /// True when `is_complete` and `sum_best_asks_cents < 100` (buy-all-intervals lock).
    pub asks_below_one: bool,
    /// True when `is_complete` and `sum_best_bids_cents > 100` (sell-all-intervals lock).
    pub bids_above_one: bool,
    /// Edge-strike arbitrage violations detected against matching intervals.
    pub edge_strike_violations: Vec<EdgeStrikeViolation>,
    /// Edge strikes skipped because their matching intervals are absent or missing a bid or ask.
    pub incomplete_edge_strikes: Vec<EdgeStrikeKey>,
}

/// Key for identifying a specific market within a surface
/// Markets are segmented by instrument type (interval range or edge strike)
#[derive(Debug, Clone, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub enum MarketKey {
    /// Standard limit/market orders (no specific interval/strike)
    Standard,
    /// Interval claim market with specific range
    IntervalClaim {
        lower_bound_cents: i64, // Using cents for hashability
        upper_bound_cents: i64,
    },
    /// Edge strike market with specific parameters
    EdgeStrike {
        threshold_cents: i64,
        direction: StrikeDirection,
    },
}

impl MarketKey {
    /// Create a market key from an order type
    pub fn from_order_type(order_type: &OrderType) -> Self {
        match order_type {
            OrderType::IntervalClaim { range } => MarketKey::IntervalClaim {
                lower_bound_cents: (range.lower_bound * 100.0) as i64,
                upper_bound_cents: (range.upper_bound * 100.0) as i64,
            },
            OrderType::EdgeStrike { strike } => MarketKey::EdgeStrike {
                threshold_cents: (strike.threshold * 100.0) as i64,
                direction: strike.direction,
            },
            OrderType::Market | OrderType::Limit => MarketKey::Standard,
        }
    }
}

/// Price-level entry in the order book
#[derive(Debug, Clone, Default)]
pub struct PriceLevel {
    pub orders: Vec<Order>,
    pub total_quantity: u64,
}

impl PriceLevel {
    pub fn new() -> Self {
        Self {
            orders: Vec::new(),
            total_quantity: 0,
        }
    }

    pub fn add(&mut self, order: Order) {
        self.total_quantity += order.quantity;
        self.orders.push(order);
    }

    pub fn remove(&mut self, order_id: &OrderId) -> Option<Order> {
        if let Some(pos) = self.orders.iter().position(|o| o.id == *order_id) {
            let order = self.orders.remove(pos);
            self.total_quantity = self.total_quantity.saturating_sub(order.quantity);
            return Some(order);
        }
        None
    }

    pub fn is_empty(&self) -> bool {
        self.orders.is_empty()
    }
}

/// Single-sided order book (bids or asks)
#[derive(Debug, Clone)]
pub struct HalfBook {
    pub levels: BTreeMap<u64, PriceLevel>, // price -> level
}

impl HalfBook {
    pub fn new() -> Self {
        Self {
            levels: BTreeMap::new(),
        }
    }

    pub fn add_order(&mut self, order: Order) {
        let price = order.price.unwrap_or(0);
        self.levels.entry(price).or_default().add(order);
    }

    pub fn remove_order(&mut self, order_id: &OrderId) -> Option<Order> {
        for (price, level) in self.levels.iter_mut() {
            if let Some(order) = level.remove(order_id) {
                let _price = *price;
                // Clean up empty levels
                if level.is_empty() {
                    // Can't remove during iteration, mark for later
                }
                return Some(order);
            }
        }
        None
    }

    /// Remove empty price levels
    pub fn cleanup(&mut self) {
        self.levels.retain(|_, level| !level.is_empty());
    }

    pub fn best_price(&self, ascending: bool) -> Option<u64> {
        if ascending {
            self.levels.keys().next().copied()
        } else {
            self.levels.keys().next_back().copied()
        }
    }

    pub fn total_depth(&self) -> u64 {
        self.levels.values().map(|l| l.total_quantity).sum()
    }

    pub fn level_count(&self) -> usize {
        self.levels.len()
    }
}

impl Default for HalfBook {
    fn default() -> Self {
        Self::new()
    }
}

/// Market-specific order book (handles one instrument within a surface)
#[derive(Debug, Clone)]
pub struct MarketOrderBook {
    pub market_key: MarketKey,
    pub bids: HalfBook,
    pub asks: HalfBook,
}

impl MarketOrderBook {
    pub fn new(market_key: MarketKey) -> Self {
        Self {
            market_key,
            bids: HalfBook::new(),
            asks: HalfBook::new(),
        }
    }

    pub fn add_order(&mut self, order: Order) {
        match order.side {
            OrderSide::Buy => self.bids.add_order(order),
            OrderSide::Sell => self.asks.add_order(order),
        }
    }

    pub fn remove_order(&mut self, order_id: &OrderId) -> Option<Order> {
        if let Some(order) = self.bids.remove_order(order_id) {
            self.bids.cleanup();
            return Some(order);
        }
        if let Some(order) = self.asks.remove_order(order_id) {
            self.asks.cleanup();
            return Some(order);
        }
        None
    }

    pub fn best_bid(&self) -> Option<u64> {
        self.bids.best_price(false) // Descending - highest first
    }

    pub fn best_ask(&self) -> Option<u64> {
        self.asks.best_price(true) // Ascending - lowest first
    }

    pub fn spread(&self) -> Option<u64> {
        match (self.best_bid(), self.best_ask()) {
            (Some(bid), Some(ask)) => Some(ask.saturating_sub(bid)),
            _ => None,
        }
    }

    pub fn mid_price(&self) -> Option<f64> {
        match (self.best_bid(), self.best_ask()) {
            (Some(bid), Some(ask)) => Some((bid as f64 + ask as f64) / 2.0),
            _ => None,
        }
    }
}

/// Order book for a specific surface, containing multiple markets
/// (interval claims at different ranges, edge strikes at different thresholds)
#[derive(Debug, Clone)]
pub struct OrderBook {
    pub surface_id: SurfaceId,
    /// Markets keyed by instrument type
    markets: HashMap<MarketKey, MarketOrderBook>,
    /// Legacy flat structure for backward compatibility
    pub bids: BTreeMap<u64, Vec<Order>>,
    pub asks: BTreeMap<u64, Vec<Order>>,
}

impl OrderBook {
    pub fn new(surface_id: SurfaceId) -> Self {
        Self {
            surface_id,
            markets: HashMap::new(),
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
        }
    }

    /// Add an order to the appropriate market
    pub fn add_order(&mut self, order: Order) {
        let market_key = MarketKey::from_order_type(&order.order_type);
        let price = order.price.unwrap_or(0);

        // Add to segmented market
        self.markets
            .entry(market_key)
            .or_insert_with(|| MarketOrderBook::new(MarketKey::from_order_type(&order.order_type)))
            .add_order(order.clone());

        // Also maintain legacy flat structure for backward compatibility
        match order.side {
            OrderSide::Buy => {
                self.bids.entry(price).or_default().push(order);
            }
            OrderSide::Sell => {
                self.asks.entry(price).or_default().push(order);
            }
        }
    }

    /// Remove an order by ID (searches all markets)
    pub fn remove_order(&mut self, order_id: &OrderId) -> Option<Order> {
        // Search in segmented markets
        for market in self.markets.values_mut() {
            if let Some(order) = market.remove_order(order_id) {
                // Also remove from legacy structure
                self.remove_from_legacy(order_id);
                return Some(order);
            }
        }

        // Fallback: search in legacy structure
        self.remove_from_legacy(order_id)
    }

    fn remove_from_legacy(&mut self, order_id: &OrderId) -> Option<Order> {
        // Search bids
        for (price, orders) in self.bids.iter_mut() {
            if let Some(pos) = orders.iter().position(|o| o.id == *order_id) {
                let order = orders.remove(pos);
                if orders.is_empty() {
                    let _price = *price;
                    // Will clean up later
                }
                return Some(order);
            }
        }

        // Search asks
        for orders in self.asks.values_mut() {
            if let Some(pos) = orders.iter().position(|o| o.id == *order_id) {
                let order = orders.remove(pos);
                return Some(order);
            }
        }

        // Clean up empty levels
        self.bids.retain(|_, orders| !orders.is_empty());
        self.asks.retain(|_, orders| !orders.is_empty());

        None
    }

    /// Get market for a specific instrument type
    pub fn get_market(&self, market_key: &MarketKey) -> Option<&MarketOrderBook> {
        self.markets.get(market_key)
    }

    /// Get mutable market for a specific instrument type
    pub fn get_market_mut(&mut self, market_key: &MarketKey) -> Option<&mut MarketOrderBook> {
        self.markets.get_mut(market_key)
    }

    /// Get or create market for a specific instrument type
    pub fn get_or_create_market(&mut self, market_key: MarketKey) -> &mut MarketOrderBook {
        self.markets
            .entry(market_key.clone())
            .or_insert_with(|| MarketOrderBook::new(market_key))
    }

    /// List all active markets in this order book
    pub fn list_markets(&self) -> Vec<&MarketKey> {
        self.markets.keys().collect()
    }

    /// Get best bid across all markets (legacy)
    pub fn get_best_bid(&self) -> Option<&Order> {
        self.bids
            .iter()
            .rev()
            .find_map(|(_, orders)| orders.first())
    }

    /// Get best ask across all markets (legacy)
    pub fn get_best_ask(&self) -> Option<&Order> {
        self.asks.iter().find_map(|(_, orders)| orders.first())
    }

    /// Get total order count
    pub fn order_count(&self) -> usize {
        self.bids.values().map(|v| v.len()).sum::<usize>()
            + self.asks.values().map(|v| v.len()).sum::<usize>()
    }

    /// Check coherence across a surface's interval-claim ladder and edge-strike books.
    ///
    /// `expected_intervals` defines the exhaustive set of mutually exclusive intervals
    /// that make up a complete ladder. All prices and sums use the engine's integer
    /// price units (cents, where `100` cents = probability `1.0`) to avoid float drift.
    ///
    /// Missing intervals or empty bid/ask sides are reported via `missing_intervals`,
    /// `None` sums, and `incomplete_edge_strikes` rather than treated as zero prices or
    /// flagged as arbitrage.
    pub fn ladder_coherence(&self, expected_intervals: &[IntervalBound]) -> LadderCoherence {
        let intervals: Vec<IntervalBound> = expected_intervals
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();

        let mut missing_intervals = Vec::new();
        let mut quotes: HashMap<IntervalBound, (Option<u64>, Option<u64>)> = HashMap::new();
        let mut bid_sum: Option<u64> = (!intervals.is_empty()).then_some(0);
        let mut ask_sum: Option<u64> = (!intervals.is_empty()).then_some(0);

        for &bound in &intervals {
            let key = MarketKey::IntervalClaim {
                lower_bound_cents: bound.lower_bound_cents,
                upper_bound_cents: bound.upper_bound_cents,
            };
            let (bid, ask) = match self.markets.get(&key) {
                Some(market) => (market.best_bid(), market.best_ask()),
                None => (None, None),
            };
            match bid {
                Some(b) => bid_sum = bid_sum.map(|acc| acc.saturating_add(b)),
                None => bid_sum = None,
            }
            match ask {
                Some(a) => ask_sum = ask_sum.map(|acc| acc.saturating_add(a)),
                None => ask_sum = None,
            }
            if bid.is_none() || ask.is_none() {
                missing_intervals.push(bound);
            }
            quotes.insert(bound, (bid, ask));
        }

        let is_complete = !intervals.is_empty() && missing_intervals.is_empty();
        let sum_mids_cents = match (is_complete, bid_sum, ask_sum) {
            (true, Some(b), Some(a)) => Some((b as f64 + a as f64) / 2.0),
            _ => None,
        };
        let asks_below_one = is_complete && ask_sum.is_some_and(|a| a < FULL_PROBABILITY_CENTS);
        let bids_above_one = is_complete && bid_sum.is_some_and(|b| b > FULL_PROBABILITY_CENTS);

        let mut strikes: Vec<(EdgeStrikeKey, &MarketOrderBook)> = self
            .markets
            .iter()
            .filter_map(|(key, book)| match key {
                MarketKey::EdgeStrike {
                    threshold_cents,
                    direction,
                } => Some((
                    EdgeStrikeKey {
                        threshold_cents: *threshold_cents,
                        direction: *direction,
                    },
                    book,
                )),
                _ => None,
            })
            .collect();
        strikes.sort_by_key(|(s, _)| {
            (
                s.threshold_cents,
                matches!(s.direction, StrikeDirection::Below),
            )
        });

        let mut edge_strike_violations = Vec::new();
        let mut incomplete_edge_strikes = Vec::new();

        for (strike, market) in strikes {
            let matching: Vec<IntervalBound> = intervals
                .iter()
                .copied()
                .filter(|b| match strike.direction {
                    StrikeDirection::Above => b.lower_bound_cents >= strike.threshold_cents,
                    StrikeDirection::Below => b.upper_bound_cents <= strike.threshold_cents,
                })
                .collect();

            if matching.is_empty() {
                incomplete_edge_strikes.push(strike);
                continue;
            }

            let mut m_bid_sum: u64 = 0;
            let mut m_ask_sum: u64 = 0;
            let mut complete_match = true;
            for bound in matching {
                match quotes.get(&bound).copied() {
                    Some((Some(b), Some(a))) => {
                        m_bid_sum = m_bid_sum.saturating_add(b);
                        m_ask_sum = m_ask_sum.saturating_add(a);
                    }
                    _ => {
                        complete_match = false;
                        break;
                    }
                }
            }
            if !complete_match {
                incomplete_edge_strikes.push(strike);
                continue;
            }

            if let Some(strike_bid) = market.best_bid() {
                if strike_bid > m_ask_sum {
                    edge_strike_violations.push(EdgeStrikeViolation {
                        strike,
                        kind: LadderArbitrageKind::BidAboveIntervalAsks,
                        strike_price_cents: strike_bid,
                        interval_sum_cents: m_ask_sum,
                    });
                }
            }
            if let Some(strike_ask) = market.best_ask() {
                if strike_ask < m_bid_sum {
                    edge_strike_violations.push(EdgeStrikeViolation {
                        strike,
                        kind: LadderArbitrageKind::AskBelowIntervalBids,
                        strike_price_cents: strike_ask,
                        interval_sum_cents: m_bid_sum,
                    });
                }
            }
        }

        LadderCoherence {
            expected_intervals: intervals,
            missing_intervals,
            is_complete,
            sum_best_bids_cents: bid_sum,
            sum_best_asks_cents: ask_sum,
            sum_mids_cents,
            asks_below_one,
            bids_above_one,
            edge_strike_violations,
            incomplete_edge_strikes,
        }
    }

    /// Get order book summary
    pub fn summary(&self) -> OrderBookSummary {
        OrderBookSummary {
            surface_id: self.surface_id.clone(),
            bid_levels: self.bids.len(),
            ask_levels: self.asks.len(),
            total_bid_quantity: self
                .bids
                .values()
                .flat_map(|v| v.iter())
                .map(|o| o.quantity)
                .sum(),
            total_ask_quantity: self
                .asks
                .values()
                .flat_map(|v| v.iter())
                .map(|o| o.quantity)
                .sum(),
            market_count: self.markets.len(),
            best_bid: self.bids.keys().next_back().copied(),
            best_ask: self.asks.keys().next().copied(),
        }
    }
}

/// Order book summary statistics
#[derive(Debug, Clone)]
pub struct OrderBookSummary {
    pub surface_id: SurfaceId,
    pub bid_levels: usize,
    pub ask_levels: usize,
    pub total_bid_quantity: u64,
    pub total_ask_quantity: u64,
    pub market_count: usize,
    pub best_bid: Option<u64>,
    pub best_ask: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use uuid::Uuid;

    fn create_test_order(side: OrderSide, price: u64, quantity: u64) -> Order {
        Order {
            id: Uuid::new_v4(),
            surface_id: "TEST".to_string(),
            hedger_id: "hedger1".to_string(),
            side,
            order_type: OrderType::Limit,
            quantity,
            price: Some(price),
            timestamp: Utc::now(),
            status: OrderStatus::Pending,
        }
    }

    fn create_interval_order(side: OrderSide, price: u64, lower: f64, upper: f64) -> Order {
        Order {
            id: Uuid::new_v4(),
            surface_id: "TEST".to_string(),
            hedger_id: "hedger1".to_string(),
            side,
            order_type: OrderType::IntervalClaim {
                range: IntervalRange {
                    lower_bound: lower,
                    upper_bound: upper,
                    description: format!("{}-{}", lower, upper),
                },
            },
            quantity: 10,
            price: Some(price),
            timestamp: Utc::now(),
            status: OrderStatus::Pending,
        }
    }

    fn create_edge_strike_order(
        side: OrderSide,
        price: u64,
        threshold: f64,
        direction: StrikeDirection,
    ) -> Order {
        Order {
            id: Uuid::new_v4(),
            surface_id: "TEST".to_string(),
            hedger_id: "hedger1".to_string(),
            side,
            order_type: OrderType::EdgeStrike {
                strike: EdgeStrike {
                    threshold,
                    direction,
                    description: format!("{:?} {}", direction, threshold),
                },
            },
            quantity: 10,
            price: Some(price),
            timestamp: Utc::now(),
            status: OrderStatus::Pending,
        }
    }

    #[test]
    fn test_market_key_creation() {
        let limit_order = create_test_order(OrderSide::Buy, 100, 10);
        assert_eq!(
            MarketKey::from_order_type(&limit_order.order_type),
            MarketKey::Standard
        );

        let interval_order = create_interval_order(OrderSide::Buy, 100, 0.0, 100.0);
        match MarketKey::from_order_type(&interval_order.order_type) {
            MarketKey::IntervalClaim {
                lower_bound_cents,
                upper_bound_cents,
            } => {
                assert_eq!(lower_bound_cents, 0);
                assert_eq!(upper_bound_cents, 10000);
            }
            _ => panic!("Expected IntervalClaim"),
        }

        let edge_order =
            create_edge_strike_order(OrderSide::Buy, 100, 50.0, StrikeDirection::Above);
        match MarketKey::from_order_type(&edge_order.order_type) {
            MarketKey::EdgeStrike {
                threshold_cents,
                direction,
            } => {
                assert_eq!(threshold_cents, 5000);
                assert_eq!(direction, StrikeDirection::Above);
            }
            _ => panic!("Expected EdgeStrike"),
        }
    }

    #[test]
    fn test_order_book_add_and_remove() {
        let mut book = OrderBook::new("TEST".to_string());

        let order = create_test_order(OrderSide::Buy, 100, 10);
        let order_id = order.id;

        book.add_order(order);
        assert_eq!(book.order_count(), 1);

        let removed = book.remove_order(&order_id);
        assert!(removed.is_some());
        assert_eq!(book.order_count(), 0);
    }

    #[test]
    fn test_market_segmentation() {
        let mut book = OrderBook::new("TEST".to_string());

        // Add orders for different markets
        let standard_order = create_test_order(OrderSide::Buy, 100, 10);
        let interval_order_1 = create_interval_order(OrderSide::Buy, 50, 0.0, 50.0);
        let interval_order_2 = create_interval_order(OrderSide::Buy, 60, 50.0, 100.0);
        let edge_order =
            create_edge_strike_order(OrderSide::Sell, 40, 75.0, StrikeDirection::Above);

        book.add_order(standard_order);
        book.add_order(interval_order_1);
        book.add_order(interval_order_2);
        book.add_order(edge_order);

        // Should have 4 different markets
        assert_eq!(book.markets.len(), 4);
        assert_eq!(book.order_count(), 4);

        // Check specific markets
        let standard_market = book.get_market(&MarketKey::Standard);
        assert!(standard_market.is_some());

        let interval_market = book.get_market(&MarketKey::IntervalClaim {
            lower_bound_cents: 0,
            upper_bound_cents: 5000,
        });
        assert!(interval_market.is_some());
    }

    #[test]
    fn test_order_book_summary() {
        let mut book = OrderBook::new("TEST".to_string());

        book.add_order(create_test_order(OrderSide::Buy, 100, 10));
        book.add_order(create_test_order(OrderSide::Buy, 99, 20));
        book.add_order(create_test_order(OrderSide::Sell, 101, 15));

        let summary = book.summary();
        assert_eq!(summary.bid_levels, 2);
        assert_eq!(summary.ask_levels, 1);
        assert_eq!(summary.total_bid_quantity, 30);
        assert_eq!(summary.total_ask_quantity, 15);
        assert_eq!(summary.best_bid, Some(100));
        assert_eq!(summary.best_ask, Some(101));
    }

    #[test]
    fn test_half_book_operations() {
        let mut half = HalfBook::new();

        let order1 = create_test_order(OrderSide::Buy, 100, 10);
        let order2 = create_test_order(OrderSide::Buy, 100, 20);
        let order3 = create_test_order(OrderSide::Buy, 99, 15);
        let id1 = order1.id;

        half.add_order(order1);
        half.add_order(order2);
        half.add_order(order3);

        assert_eq!(half.level_count(), 2);
        assert_eq!(half.total_depth(), 45);
        assert_eq!(half.best_price(false), Some(100)); // Descending

        // Remove order
        let removed = half.remove_order(&id1);
        assert!(removed.is_some());
        half.cleanup();

        assert_eq!(half.total_depth(), 35);
    }

    fn bound(lower_cents: i64, upper_cents: i64) -> IntervalBound {
        IntervalBound {
            lower_bound_cents: lower_cents,
            upper_bound_cents: upper_cents,
        }
    }

    fn three_bucket_ladder() -> Vec<IntervalBound> {
        vec![bound(0, 5000), bound(5000, 10000), bound(10000, 15000)]
    }

    fn quote_interval(book: &mut OrderBook, lower: f64, upper: f64, bid: u64, ask: u64) {
        book.add_order(create_interval_order(OrderSide::Buy, bid, lower, upper));
        book.add_order(create_interval_order(OrderSide::Sell, ask, lower, upper));
    }

    #[test]
    fn ladder_coherence_accepts_coherent_ladder_and_strikes() {
        let mut book = OrderBook::new("TEST".to_string());
        quote_interval(&mut book, 0.0, 50.0, 29, 31);
        quote_interval(&mut book, 50.0, 100.0, 39, 41);
        quote_interval(&mut book, 100.0, 150.0, 29, 31);

        // Above 50 matches [50, 100) + [100, 150): bids sum 68, asks sum 72.
        book.add_order(create_edge_strike_order(
            OrderSide::Buy,
            69,
            50.0,
            StrikeDirection::Above,
        ));
        book.add_order(create_edge_strike_order(
            OrderSide::Sell,
            71,
            50.0,
            StrikeDirection::Above,
        ));

        let report = book.ladder_coherence(&three_bucket_ladder());
        assert!(report.is_complete);
        assert!(report.missing_intervals.is_empty());
        assert_eq!(report.sum_best_bids_cents, Some(97));
        assert_eq!(report.sum_best_asks_cents, Some(103));
        assert_eq!(report.sum_mids_cents, Some(100.0));
        assert!(!report.asks_below_one);
        assert!(!report.bids_above_one);
        assert!(report.edge_strike_violations.is_empty());
        assert!(report.incomplete_edge_strikes.is_empty());
    }

    #[test]
    fn ladder_coherence_flags_asks_below_one_and_bids_above_one() {
        let mut low_asks = OrderBook::new("LOW".to_string());
        quote_interval(&mut low_asks, 0.0, 50.0, 25, 30);
        quote_interval(&mut low_asks, 50.0, 100.0, 25, 30);
        quote_interval(&mut low_asks, 100.0, 150.0, 25, 35);
        let low = low_asks.ladder_coherence(&three_bucket_ladder());
        assert!(low.is_complete);
        assert_eq!(low.sum_best_asks_cents, Some(95));
        assert!(low.asks_below_one);
        assert!(!low.bids_above_one);

        let mut high_bids = OrderBook::new("HIGH".to_string());
        quote_interval(&mut high_bids, 0.0, 50.0, 35, 40);
        quote_interval(&mut high_bids, 50.0, 100.0, 35, 40);
        quote_interval(&mut high_bids, 100.0, 150.0, 35, 40);
        let high = high_bids.ladder_coherence(&three_bucket_ladder());
        assert!(high.is_complete);
        assert_eq!(high.sum_best_bids_cents, Some(105));
        assert!(!high.asks_below_one);
        assert!(high.bids_above_one);
    }

    #[test]
    fn ladder_coherence_reports_missing_interval_and_empty_side_without_zeroing() {
        let mut book = OrderBook::new("INC".to_string());
        quote_interval(&mut book, 0.0, 50.0, 20, 25);
        // Second interval has only a bid (no ask).
        book.add_order(create_interval_order(OrderSide::Buy, 30, 50.0, 100.0));
        // Third interval is absent entirely.
        book.add_order(create_edge_strike_order(
            OrderSide::Buy,
            90,
            50.0,
            StrikeDirection::Above,
        ));

        let report = book.ladder_coherence(&three_bucket_ladder());
        assert!(!report.is_complete);
        assert_eq!(
            report.missing_intervals,
            vec![bound(5000, 10000), bound(10000, 15000)]
        );
        assert_eq!(report.sum_best_bids_cents, None);
        assert_eq!(report.sum_best_asks_cents, None);
        assert_eq!(report.sum_mids_cents, None);
        assert!(!report.asks_below_one);
        assert!(!report.bids_above_one);
        assert!(report.edge_strike_violations.is_empty());
        assert_eq!(
            report.incomplete_edge_strikes,
            vec![EdgeStrikeKey {
                threshold_cents: 5000,
                direction: StrikeDirection::Above,
            }]
        );
    }

    #[test]
    fn ladder_coherence_flags_edge_strike_violations() {
        let mut book = OrderBook::new("STRIKE".to_string());
        quote_interval(&mut book, 0.0, 50.0, 29, 31);
        quote_interval(&mut book, 50.0, 100.0, 39, 41);
        quote_interval(&mut book, 100.0, 150.0, 29, 31);

        // Above 50 matches [50, 100) + [100, 150): bids 68, asks 72. Bid 75 > 72.
        book.add_order(create_edge_strike_order(
            OrderSide::Buy,
            75,
            50.0,
            StrikeDirection::Above,
        ));
        // Below 50 matches [0, 50): bid 29, ask 31. Ask 25 < 29.
        book.add_order(create_edge_strike_order(
            OrderSide::Sell,
            25,
            50.0,
            StrikeDirection::Below,
        ));

        let report = book.ladder_coherence(&three_bucket_ladder());
        assert!(report.is_complete);
        assert_eq!(
            report.edge_strike_violations,
            vec![
                EdgeStrikeViolation {
                    strike: EdgeStrikeKey {
                        threshold_cents: 5000,
                        direction: StrikeDirection::Above,
                    },
                    kind: LadderArbitrageKind::BidAboveIntervalAsks,
                    strike_price_cents: 75,
                    interval_sum_cents: 72,
                },
                EdgeStrikeViolation {
                    strike: EdgeStrikeKey {
                        threshold_cents: 5000,
                        direction: StrikeDirection::Below,
                    },
                    kind: LadderArbitrageKind::AskBelowIntervalBids,
                    strike_price_cents: 25,
                    interval_sum_cents: 29,
                },
            ]
        );
    }
}
