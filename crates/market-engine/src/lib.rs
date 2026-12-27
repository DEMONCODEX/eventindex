mod engine;
mod matching;
mod order_book;
mod storage;

pub use engine::{
    MarketEngineConfig, MarketEngineModule, Module as EngineModule,
    ModuleStatus as EngineModuleStatus,
};
pub use matching::{MatchingEngine, OrderResult};
pub use order_book::{
    EdgeStrikeKey, EdgeStrikeViolation, HalfBook, IntervalBound, LadderArbitrageKind,
    LadderCoherence, MarketKey, MarketOrderBook, OrderBook, OrderBookSummary, PriceLevel,
    FULL_PROBABILITY_CENTS,
};
pub use storage::{MarketStorage, StorageStats};
