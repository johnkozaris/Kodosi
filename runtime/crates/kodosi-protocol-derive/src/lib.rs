//! Keep dispatch, reply correlation and limits tied to the same fields Serde puts on the wire.
mod checked;

use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Error, Field, LitStr, Type, parse_macro_input};

/// The run of the session that the person saw. `request_in` names a field that holds it with the request ID.
const INCARNATION: &str = "expected_runtime_incarnation_id";

/// Fields that many commands have, and the method that gives each of them.
const SHARED: [(&str, &str); 3] = [
    ("session_id", "session_id"),
    (INCARNATION, "incarnation_id"),
    ("project_id", "project_id"),
];

#[proc_macro_derive(Command, attributes(request_in))]
pub fn command(input: TokenStream) -> TokenStream {
    accessors(parse_macro_input!(input), true).unwrap_or_else(compile_error)
}

#[proc_macro_derive(Event)]
pub fn event(input: TokenStream) -> TokenStream {
    accessors(parse_macro_input!(input), false).unwrap_or_else(compile_error)
}

#[proc_macro_derive(Checked, attributes(check))]
pub fn checked(input: TokenStream) -> TokenStream {
    checked::derive(&parse_macro_input!(input)).unwrap_or_else(compile_error)
}

fn compile_error(error: Error) -> TokenStream {
    error.into_compile_error().into()
}

fn is_optional(field: &Field) -> bool {
    matches!(&field.ty, Type::Path(path)
        if path.path.segments.last().is_some_and(|part| part.ident == "Option"))
}

fn accessors(input: DeriveInput, command: bool) -> syn::Result<TokenStream> {
    let name = input.ident;
    let Data::Enum(data) = input.data else {
        return Err(Error::new_spanned(name, "expected a protocol enum"));
    };
    let mut tags = Vec::new();
    let mut requests = Vec::new();
    let mut shared = SHARED.map(|_| Vec::new());
    for variant in data.variants {
        let id = variant.ident;
        let mut tag = None;
        let mut nested = None;
        for attr in variant.attrs {
            if attr.path().is_ident("serde") {
                attr.parse_nested_meta(|meta| {
                    if !meta.path.is_ident("rename") {
                        return Err(meta.error("expected a protocol name"));
                    }
                    tag = Some(meta.value()?.parse::<LitStr>()?);
                    Ok(())
                })?;
            } else if attr.path().is_ident("request_in") {
                nested = Some(attr.parse_args::<syn::Ident>()?);
            }
        }
        let tag = tag.ok_or_else(|| Error::new_spanned(&id, "missing Serde name"))?;
        tags.push(quote!(Self::#id { .. } => #tag,));
        let direct = variant
            .fields
            .iter()
            .any(|f| f.ident.as_ref().is_some_and(|field| field == "request_id"));
        for (arms, (known, _)) in shared.iter_mut().zip(SHARED) {
            let named = |field: &&Field| field.ident.as_ref().is_some_and(|name| name == known);
            if let Some(field) = variant.fields.iter().find(named) {
                let name = &field.ident;
                let value = if is_optional(field) {
                    quote!(#name.as_deref())
                } else {
                    quote!(Some(#name))
                };
                arms.push(quote!(Self::#id {#name, ..} => #value,));
            } else if let Some(field) = nested.as_ref().filter(|_| known == INCARNATION) {
                let name = format_ident!("{known}");
                arms.push(quote!(Self::#id {#field, ..} => Some(& #field.#name),));
            }
        }
        requests.push(match (command, direct, nested) {
            (true, true, None) => quote!(Self::#id {request_id, ..} => request_id,),
            (true, false, Some(field)) => quote!(Self::#id {#field, ..} => & #field.request_id,),
            (false, true, None) => quote!(Self::#id {request_id, ..} => Some(request_id),),
            (false, false, None) => quote!(Self::#id { .. } => None,),
            _ => {
                return Err(Error::new_spanned(
                    id,
                    "a command needs exactly one request ID",
                ));
            }
        });
    }
    let (method, result) = if command {
        (quote!(operation), quote!(&str))
    } else {
        (quote!(kind), quote!(Option<&str>))
    };
    let shared = shared
        .iter()
        .zip(SHARED)
        .filter(|_| command)
        .map(|(arms, (_, method))| {
            let method = format_ident!("{method}");
            quote!(pub fn #method(&self) -> Option<&str> { match self { #(#arms)* _ => None } })
        });
    Ok(quote! {
        impl #name {
            pub const fn #method(&self) -> &'static str { match self { #(#tags)* } }
            pub fn request_id(&self) -> #result { match self { #(#requests)* } }
            #(#shared)*
        }
    }
    .into())
}
