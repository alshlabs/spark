use std::sync::Arc;

use rquickjs::Ctx;
use rquickjs::Function;
use rquickjs::prelude::Async;

use super::super::QuickjsBindings;
use super::super::deadline::Deadline;
use super::throw;

pub(crate) fn storage<'js>(
  js: &Ctx<'js>,
  bindings: &impl QuickjsBindings,
  deadline: Option<&Arc<Deadline>>,
) -> rquickjs::Result<()> {
  storage_session(js, bindings)?;
  storage_workflow(js, bindings)?;
  js.globals()
    .set("__session_workflow_run_id__", bindings.workflow_run_id())?;
  js.globals()
    .set("__workflow_workflow_id__", bindings.workflow_id())?;
  js.globals()
    .set("__spark_public_url__", bindings.public_url())?;
  js.globals().set(
    "__workflow_env_get__",
    Function::new(js.clone(), {
      let bindings = bindings.clone();
      move |key: String| bindings.workflow_env_get(&key)
    })?
    .with_name("__workflow_env_get__")?,
  )?;
  js.globals().set(
    "__spark_cancel_workflow_run__",
    Function::new(js.clone(), {
      let bindings = bindings.clone();
      Async(move |id: String| {
        let bindings = bindings.clone();
        async move { bindings.cancel_workflow_run(id).await }
      })
    })?
    .with_name("__spark_cancel_workflow_run__")?,
  )?;
  js.globals().set(
    "__spark_concurrency_claim__",
    Function::new(js.clone(), {
      let bindings = bindings.clone();
      let deadline = deadline.cloned();
      Async(move |js: Ctx<'js>, key: String| {
        let bindings = bindings.clone();
        let pause = deadline.as_ref().map(Deadline::pause);
        async move {
          let claimed = bindings.claim_concurrency_key(key).await;
          drop(pause);
          claimed.map_err(|message| rquickjs::Exception::throw_message(&js, &message))
        }
      })
    })?
    .with_name("__spark_concurrency_claim__")?,
  )?;
  js.eval(include_str!("storage.js"))
}

fn storage_session<'js>(
  js: &Ctx<'js>,
  bindings: &impl QuickjsBindings,
) -> rquickjs::Result<()> {
  let globals = js.globals();

  globals.set(
    "__storage_session_get_item__",
    Function::new(js.clone(), {
      let bindings = bindings.clone();
      Async(move |js: Ctx<'js>, key: String| {
        let bindings = bindings.clone();
        async move {
          bindings
            .storage_session_get_item(key)
            .await
            .map_err(|error| throw(&js, &error))
        }
      })
    })?
    .with_name("__storage_session_get_item__")?,
  )?;

  globals.set(
    "__storage_session_set_item__",
    Function::new(js.clone(), {
      let bindings = bindings.clone();
      Async(move |js: Ctx<'js>, key: String, value: String| {
        let bindings = bindings.clone();
        async move {
          bindings
            .storage_session_set_item(key, value)
            .await
            .map_err(|error| throw(&js, &error))
        }
      })
    })?
    .with_name("__storage_session_set_item__")?,
  )?;

  globals.set(
    "__storage_session_remove_item__",
    Function::new(js.clone(), {
      let bindings = bindings.clone();
      Async(move |js: Ctx<'js>, key: String| {
        let bindings = bindings.clone();
        async move {
          bindings
            .storage_session_remove_item(key)
            .await
            .map_err(|error| throw(&js, &error))
        }
      })
    })?
    .with_name("__storage_session_remove_item__")?,
  )?;

  globals.set(
    "__session_set_title__",
    Function::new(js.clone(), {
      let bindings = bindings.clone();
      Async(move |js: Ctx<'js>, title: String| {
        let bindings = bindings.clone();
        async move {
          bindings
            .set_session_title(title)
            .await
            .map_err(|error| throw(&js, &error))
        }
      })
    })?
    .with_name("__session_set_title__")?,
  )?;

  globals.set(
    "__storage_session_clear__",
    Function::new(js.clone(), {
      let bindings = bindings.clone();
      Async(move |js: Ctx<'js>| {
        let bindings = bindings.clone();
        async move {
          bindings
            .storage_session_clear()
            .await
            .map_err(|error| throw(&js, &error))
        }
      })
    })?
    .with_name("__storage_session_clear__")?,
  )?;

  Ok(())
}

fn storage_workflow<'js>(
  js: &Ctx<'js>,
  bindings: &impl QuickjsBindings,
) -> rquickjs::Result<()> {
  let globals = js.globals();

  globals.set(
    "__storage_workflow_get_item__",
    Function::new(js.clone(), {
      let bindings = bindings.clone();
      Async(move |js: Ctx<'js>, key: String| {
        let bindings = bindings.clone();
        async move {
          bindings
            .storage_workflow_get_item(key)
            .await
            .map_err(|error| throw(&js, &error))
        }
      })
    })?
    .with_name("__storage_workflow_get_item__")?,
  )?;

  globals.set(
    "__storage_workflow_set_item__",
    Function::new(js.clone(), {
      let bindings = bindings.clone();
      Async(move |js: Ctx<'js>, key: String, value: String| {
        let bindings = bindings.clone();
        async move {
          bindings
            .storage_workflow_set_item(key, value)
            .await
            .map_err(|error| throw(&js, &error))
        }
      })
    })?
    .with_name("__storage_workflow_set_item__")?,
  )?;

  globals.set(
    "__storage_workflow_remove_item__",
    Function::new(js.clone(), {
      let bindings = bindings.clone();
      Async(move |js: Ctx<'js>, key: String| {
        let bindings = bindings.clone();
        async move {
          bindings
            .storage_workflow_remove_item(key)
            .await
            .map_err(|error| throw(&js, &error))
        }
      })
    })?
    .with_name("__storage_workflow_remove_item__")?,
  )?;

  globals.set(
    "__storage_workflow_clear__",
    Function::new(js.clone(), {
      let bindings = bindings.clone();
      Async(move |js: Ctx<'js>| {
        let bindings = bindings.clone();
        async move {
          bindings
            .storage_workflow_clear()
            .await
            .map_err(|error| throw(&js, &error))
        }
      })
    })?
    .with_name("__storage_workflow_clear__")?,
  )?;

  Ok(())
}
