use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::Arc;

use crate::Bot;

/// The values given to [`TempcordBuilder::service`](crate::TempcordBuilder::service), one per
/// type.
#[derive(Default, Clone)]
pub(crate) struct Services(HashMap<TypeId, Arc<dyn Any + Send + Sync>>);

impl Services {
    pub(crate) fn insert<T: Send + Sync + 'static>(&mut self, value: Arc<T>) {
        self.0.insert(TypeId::of::<T>(), value);
    }

    pub(crate) fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.0.get(&TypeId::of::<T>())?.clone().downcast().ok()
    }
}

/// A handler parameter taken from the bot rather than from the interaction.
pub trait FromBot: Sized {
    /// # Errors
    ///
    /// When the bot can't provide it.
    fn from_bot(bot: &Bot) -> crate::Result<Self>;
}

/// A service the bot was built with, shared by every handler:
///
/// ```ignore
/// Tempcord::builder().service(Database::connect(url).await?).run().await
///
/// #[command]
/// async fn top(ctx: &Context, db: Inject<Database>) -> tempcord::Result { … }
/// ```
pub struct Inject<T>(pub Arc<T>);

impl<T: Send + Sync + 'static> FromBot for Inject<T> {
    fn from_bot(bot: &Bot) -> crate::Result<Self> {
        bot.tempcord().service::<T>().map(Inject).ok_or_else(|| {
            crate::Error::msg(format!(
                "No `{}` service; add it with `Tempcord::builder().service(…)`.",
                type_name::<T>()
            ))
        })
    }
}

impl<T> Deref for Inject<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> Clone for Inject<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> From<Inject<T>> for Arc<T> {
    fn from(inject: Inject<T>) -> Self {
        inject.0
    }
}
