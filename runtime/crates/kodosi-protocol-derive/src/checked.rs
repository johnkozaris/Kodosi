//! `#[derive(Checked)]`: a type says the limits of its values where it declares them.
use proc_macro::TokenStream;
use quote::{ToTokens, quote};
use syn::{Data, DeriveInput, Error, Expr, Fields, Ident, Meta, Token, punctuated::Punctuated};

pub(super) fn derive(input: &DeriveInput) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let checks = match &input.data {
        Data::Struct(data) => {
            let (fields, checks) = checks(&data.fields)?;
            quote!(let Self { #(#fields,)* .. } = self; #(#checks)*)
        }
        Data::Enum(data) => {
            let mut arms = Vec::new();
            for variant in &data.variants {
                let id = &variant.ident;
                let (fields, checks) = checks(&variant.fields)?;
                if !fields.is_empty() {
                    arms.push(quote!(Self::#id { #(#fields,)* .. } => { #(#checks)* }));
                }
            }
            quote!(match self { #(#arms)* _ => {} })
        }
        Data::Union(_) => return Err(Error::new_spanned(name, "a union has no checks")),
    };
    Ok(quote! {
        impl crate::protocol::check::Checked for #name {
            fn check(&self) -> crate::Result<()> {
                #checks
                Ok(())
            }
        }
    }
    .into())
}

/// `#[check]` checks a value that has limits of its own. `#[check(id, text(80))]` calls these
/// functions of `protocol::check` with the value, its name on the wire and what else they need.
fn checks(fields: &Fields) -> syn::Result<(Vec<Ident>, Vec<impl ToTokens>)> {
    let (mut names, mut checks) = (Vec::new(), Vec::new());
    for field in fields {
        let named = |attribute: &&syn::Attribute| attribute.path().is_ident("check");
        let Some(attribute) = field.attrs.iter().find(named) else {
            continue;
        };
        let Some(name) = &field.ident else {
            return Err(Error::new_spanned(field, "name this field to check it"));
        };
        names.push(name.clone());
        if matches!(attribute.meta, Meta::Path(_)) {
            checks.push(quote!(crate::protocol::check::Checked::check(#name)?;));
            continue;
        }
        let wire = on_the_wire(name);
        let rules = attribute.parse_args_with(Punctuated::<Expr, Token![,]>::parse_terminated)?;
        for rule in rules {
            checks.push(if let Expr::Call(call) = &rule {
                let (rule, args) = (&call.func, call.args.iter());
                quote!(crate::protocol::check::#rule(#name, #wire #(, #args)*)?;)
            } else {
                quote!(crate::protocol::check::#rule(#name, #wire)?;)
            });
        }
    }
    Ok((names, checks))
}

fn on_the_wire(field: &Ident) -> String {
    let field = field.to_string();
    let mut words = field.split('_');
    let mut name = words.next().unwrap_or_default().to_owned();
    for word in words {
        let (first, rest) = word.split_at(1);
        name.push_str(&first.to_ascii_uppercase());
        name.push_str(rest);
    }
    name
}
