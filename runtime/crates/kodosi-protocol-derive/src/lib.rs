//! Keep dispatch and reply correlation tied to the same fields Serde puts on the wire.
use proc_macro::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Error, LitStr, parse_macro_input};

#[proc_macro_derive(Command, attributes(request_in))]
pub fn command(input: TokenStream) -> TokenStream {
    accessors(parse_macro_input!(input), true).unwrap_or_else(compile_error)
}

#[proc_macro_derive(Event)]
pub fn event(input: TokenStream) -> TokenStream {
    accessors(parse_macro_input!(input), false).unwrap_or_else(compile_error)
}

fn compile_error(error: Error) -> TokenStream {
    error.into_compile_error().into()
}

fn accessors(input: DeriveInput, command: bool) -> syn::Result<TokenStream> {
    let name = input.ident;
    let Data::Enum(data) = input.data else {
        return Err(Error::new_spanned(name, "expected a protocol enum"));
    };
    let mut tags = Vec::new();
    let mut requests = Vec::new();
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
    Ok(quote! {
        impl #name {
            pub const fn #method(&self) -> &'static str { match self { #(#tags)* } }
            pub fn request_id(&self) -> #result { match self { #(#requests)* } }
        }
    }
    .into())
}
