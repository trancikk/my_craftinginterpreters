use crate::rlox::environment::{Env, EnvRef};
use crate::rlox::eval::RuntimeError::{IdentifierNotInitialized, IncorrectOperator, IncorrectType};
use crate::rlox::eval::Value::{Boolean, CallableValue, ClassValue, Str, Undefined};
use crate::rlox::parser::ExecFlow::{Break, Normal};
use crate::rlox::parser::{
    Block, ExecFlow, Expr, FunctionDeclaration, FunctionType, IdentifierExpr,
    Literal::{False, FloatNumber, Nil, Number, StringL, True},
    Statement,
};
use crate::rlox::token::TokenType::{And, Or, Plus};
use crate::rlox::token::{Token, TokenType};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::{Debug, Display, Formatter};
use std::ops::Neg;
use std::rc::{Rc, Weak};
use thiserror::Error;

#[derive(Debug, Clone)]
pub enum Value {
    Number(f64),
    Str(String),
    Boolean(bool),
    Nil,
    Undefined,
    CallableValue(Rc<dyn Callable>),
    ClassValue(Rc<Class>),
    ClassInstance(Rc<RefCell<ClassInstance>>),
}

#[derive(Clone, Debug)]
pub struct Class {
    name: String,
    methods: HashMap<String, LoxFunction>,
    static_methods: HashMap<String, LoxFunction>,
    self_ref: RefCell<Weak<Class>>,
    super_class: Option<Rc<Class>>,
    init_token: Option<Token>,
    arity: u8,
}

impl Class {
    pub fn get(&self, token: &Token) -> Option<LoxFunction> {
        let method = self.methods.get(&token.lexeme);
        if method.is_some() {
            method.cloned()
        } else {
            let super_class = self.super_class.as_ref()?;
            super_class.get(token)
        }
    }
}

#[derive(Clone, Debug)]
pub struct ClassInstance {
    name: String,
    properties: HashMap<String, Value>,
    class: Rc<Class>,
}

impl ClassInstance {
    pub fn new(class: &Class) -> Result<ClassInstance, RuntimeError> {
        Ok(ClassInstance {
            name: class.name.to_owned(),
            properties: Default::default(),
            class: class
                .self_ref
                .borrow()
                .upgrade()
                .expect("Class should be still alive"),
        })
    }

    pub fn bind(
        instance: &Rc<RefCell<Self>>,
        mut method: LoxFunction,
    ) -> Result<Value, RuntimeError> {
        let this_env = Env::from_env(&method.env);
        let this_instance = instance.to_owned();
        Env::define(
            &this_env,
            String::from("this"),
            Value::ClassInstance(this_instance.clone()),
        );
        method.env = this_env;
        method.this = Some(this_instance);
        if method.function_type == FunctionType::Getter {
            return method.call(vec![]);
        }
        Ok(CallableValue(Rc::new(method)))
    }
    pub fn get(instance: &Rc<RefCell<Self>>, token: &Token) -> Result<Value, RuntimeError> {
        if let Some(field) = instance.borrow().properties.get(&token.lexeme).cloned() {
            Ok(field)
        } else {
            let method = {
                let instance = instance.borrow();
                instance.class.get(token)
            };
            if let Some(method) = method {
                Self::bind(instance, method)
            } else {
                Err(RuntimeError::EvaluationError(
                    format!(
                        "Property not found on the instance of class {:?}",
                        instance.borrow().name
                    ),
                    token.to_owned(),
                ))
            }
        }
    }

    pub fn set(&mut self, token: &Token, value: Value) {
        self.properties.insert(token.lexeme.clone(), value);
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Number(a), Value::Number(b)) => a == b,
            (Str(a), Str(b)) => a == b,
            (Boolean(a), Boolean(b)) => a == b,
            (Value::Nil, Value::Nil) => true,
            (Undefined, Undefined) => true,
            // Compare pointer addresses in memory
            (CallableValue(a), CallableValue(b)) => Rc::ptr_eq(a, b),
            (Value::ClassInstance(a), Value::ClassInstance(b)) => Rc::ptr_eq(a, b),
            (ClassValue(a), ClassValue(b)) => a.get_name() == b.get_name(),
            _ => false,
        }
    }
}

#[derive(Clone)]
pub struct LoxFunction {
    function_type: FunctionType,
    pub name: Token,
    pub params: Vec<String>,
    pub env: EnvRef,
    block: Block,
    this: Option<Rc<RefCell<ClassInstance>>>,
}

pub trait Callable: Debug {
    fn call(&self, args: Vec<Value>) -> Result<Value, RuntimeError>;
    fn get_name(&self) -> String;

    fn get_arity(&self) -> u8;
}

impl Debug for LoxFunction {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let s = format!("{:?} - {:?}", self.function_type, self.name.lexeme);
        write!(f, "{}", s)
    }
}

impl Callable for LoxFunction {
    fn call(&self, args: Vec<Value>) -> Result<Value, RuntimeError> {
        let local_env = Env::from_env(&self.env);
        for (i, var) in self.params.iter().enumerate() {
            Env::define(&local_env, var.clone(), args[i].clone())
        }
        let value = eval_block_ref(&local_env, &self.block)?;
        match value {
            Normal(value) | ExecFlow::Return(value) => {
                if self.function_type == FunctionType::Init {
                    Env::get(&local_env, "this").ok_or(RuntimeError::EvaluationError(
                        "this is not defined".to_owned(),
                        self.name.to_owned(),
                    ))
                } else {
                    Ok({
                        if let Some(value) = value {
                            value
                        } else {
                            Value::Nil
                        }
                    })
                }
            }
            Break(token) => Err(RuntimeError::EvaluationError(
                String::from("Unexpected break returned from function"),
                token,
            )),
        }
    }

    fn get_name(&self) -> String {
        self.name.lexeme.clone()
    }

    fn get_arity(&self) -> u8 {
        self.params.len() as u8
    }
}

impl Callable for Class {
    fn call(&self, args: Vec<Value>) -> Result<Value, RuntimeError> {
        let new = Rc::new(RefCell::new(ClassInstance::new(self)?));
        if let Some(token) = self.init_token.clone() {
            let init_method = ClassInstance::get(&new, &token)?;
            if let CallableValue(method) = init_method {
                method.call(args)?;
            } else {
                return Err(RuntimeError::EvaluationError(
                    "Expected function as constructor".to_owned(),
                    token,
                ));
            }
        }
        Ok(Value::ClassInstance(new))
    }

    fn get_name(&self) -> String {
        self.name.clone()
    }

    fn get_arity(&self) -> u8 {
        self.arity
    }
}

impl Display for Value {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Value::Number(n) => n.to_string(),
            Str(s) => s.clone(),
            Boolean(v) => v.to_string(),
            Value::Nil => String::from("nil"),
            Undefined => String::from("undefined"),
            CallableValue(fun) => format!("<fn {}>", fun.get_name()),
            Value::ClassInstance(class_instance) => {
                format!("<class instance {:?}>", class_instance.borrow().name)
            }
            Value::ClassValue(class) => format!("<class {:?}>", class.get_name()),
        };
        write!(f, "{s}")
    }
}

#[derive(Error, Debug)]
pub enum RuntimeError {
    #[error("Unexpected operand {0:?} for operator {1}!")]
    IncorrectType(Value, Token),
    #[error("Incorrect operator `{0:?}`!")]
    IncorrectOperator(Token),
    #[error("{0:?}")]
    EvaluationError(String, Token),
    #[error("Identifier {0:?} not found!")]
    IdentifierNotFound(Token),
    #[error("Identifier {0:?} is not initialized!")]
    IdentifierNotInitialized(Token),
}

fn is_truthy(value: &Value) -> bool {
    !matches!(value, Boolean(false) | Value::Nil)
}

fn is_equal(value1: &Value, value2: &Value) -> bool {
    value1 == value2
}

pub fn eval_statement(env: &EnvRef, statement: Statement) -> Result<ExecFlow, RuntimeError> {
    eval_statement_ref(env, &statement)
}

fn eval_block_ref(env: &EnvRef, block: &Block) -> Result<ExecFlow, RuntimeError> {
    for statement in &block.statements {
        let result = eval_statement_ref(env, statement)?;
        match result {
            Normal(_) => continue,
            _ => return Ok(result),
        }
    }
    Ok(Normal(None))
}

fn function_declaration_to_lox_function(
    function_declaration: &FunctionDeclaration,
    env: &EnvRef,
) -> LoxFunction {
    let FunctionDeclaration {
        args,
        name,
        body,
        function_type,
    } = function_declaration;
    LoxFunction {
        name: name.token.clone(),
        block: body.clone(),
        params: args.iter().map(|arg| arg.lexeme.clone()).collect(),
        env: env.clone(),
        this: None,
        function_type: function_type.to_owned(),
    }
}

fn eval_statement_ref(env: &EnvRef, statement: &Statement) -> Result<ExecFlow, RuntimeError> {
    match statement {
        Statement::IfStatement {
            expr,
            then,
            else_stmnt,
        } => {
            let expr_value = eval_expr_ref(env, expr)?;
            if is_truthy(&expr_value) {
                eval_statement_ref(env, then)
            } else if let Some(else_stmnt) = else_stmnt {
                eval_statement_ref(env, else_stmnt)
            } else {
                Ok(Normal(None))
            }
        }
        Statement::WhileStatement { body, expr } => {
            while is_truthy(&eval_expr_ref(env, expr)?) {
                let result = eval_statement_ref(env, body)?;

                if let Break(_) = result {
                    break;
                } else if let Normal(_) = result {
                    continue;
                } else {
                    return Ok(result);
                }
            }
            Ok(Normal(None))
        }
        Statement::BlockStatement(block) => {
            let nested_env = Env::from_env(env);
            eval_block_ref(&nested_env, block)
        }
        Statement::VariableDeclaration(name, expr) => {
            let initial_value = match expr {
                Some(expr) => eval_expr_ref(env, expr)?,
                None => Undefined,
            };
            Env::define(env, name.lexeme.clone(), initial_value.clone());
            Ok(Normal(Some(initial_value)))
        }
        Statement::ExprStatement(expr) => {
            let result = eval_expr_ref(env, expr)?;
            Ok(Normal(Some(result)))
        }
        Statement::Print(expr) => {
            let value = eval_expr_ref(env, expr)?;
            println!("{value}");
            Ok(Normal(None))
        }
        Statement::BreakStatement(token) => Ok(Break(token.to_owned())),
        Statement::FunctionDeclaration(function_declaration) => {
            let FunctionDeclaration { name, .. } = function_declaration;
            Env::define(
                env,
                name.token.lexeme.clone(),
                CallableValue(Rc::new(function_declaration_to_lox_function(
                    function_declaration,
                    env,
                ))),
            );
            Ok(Normal(None))
        }
        Statement::ReturnStatement(_, expr) => {
            let result = if let Some(expr) = expr {
                Some(eval_expr(env, expr.clone())?)
            } else {
                None
            };
            Ok(ExecFlow::Return(result))
        }
        Statement::ClassDeclaration {
            name,
            methods,
            static_methods,
            init,
            arity,
            super_class,
        } => {
            let class_env = Env::from_env(env);
            let super_class = if let Some(super_class) = super_class {
                let resolved_class = eval_identifier(env, super_class)?;
                if let ClassValue(class) = resolved_class {
                    Env::define(&class_env, "super".to_owned(), ClassValue(class.clone()));
                    Some(class)
                } else {
                    return Err(RuntimeError::EvaluationError(
                        "Super class must be a class".to_owned(),
                        super_class.token.to_owned(),
                    ));
                }
            } else {
                None
            };
            let class = Rc::new(Class {
                arity: arity.to_owned(),
                name: name.token.lexeme.clone(),
                init_token: init.clone(),
                super_class,
                methods: methods
                    .iter()
                    .map(|method| {
                        (
                            method.name.token.lexeme.clone(),
                            function_declaration_to_lox_function(method, &class_env),
                        )
                    })
                    .collect(),
                static_methods: static_methods
                    .iter()
                    .map(|method| {
                        (
                            method.name.token.lexeme.clone(),
                            function_declaration_to_lox_function(method, env),
                        )
                    })
                    .collect(),
                self_ref: Default::default(),
            });
            *class.self_ref.borrow_mut() = Rc::downgrade(&class);
            Env::define(env, name.token.lexeme.clone(), ClassValue(class));
            Ok(Normal(None))
        }
    }
}

pub fn eval_expr(env: &EnvRef, exp: Expr) -> Result<Value, RuntimeError> {
    eval_expr_ref(env, &exp)
}

fn eval_expr_ref(env: &EnvRef, exp: &Expr) -> Result<Value, RuntimeError> {
    match exp {
        Expr::SyntaxLiteral(literal) => Ok(match literal {
            Number(value) => Value::Number(*value as f64),
            FloatNumber(value) => Value::Number(*value),
            True => Boolean(true),
            False => Boolean(false),
            Nil => Value::Nil,
            StringL(value) => Str(value.clone()),
        }),

        Expr::AssignmentExpression { left, right } => {
            let lexeme_value = &left.token.lexeme;
            let r_value = eval_expr_ref(env, right)?;
            if Env::assign_at(env, lexeme_value, r_value.clone(), &left.hops) {
                Ok(r_value)
            } else {
                Err(RuntimeError::EvaluationError(
                    format!("Variable {lexeme_value} doesn't exist"),
                    left.token.to_owned(),
                ))
            }
        }

        Expr::Binary { left, op, right } => {
            let left_value = eval_expr_ref(env, left)?;

            match op.token_type {
                Or => {
                    return if is_truthy(&left_value) {
                        Ok(Boolean(true))
                    } else {
                        let result = eval_expr_ref(env, right)?;
                        Ok(Boolean(is_truthy(&result)))
                    };
                }
                And => {
                    return if !is_truthy(&left_value) {
                        Ok(Boolean(false))
                    } else {
                        let result = eval_expr_ref(env, right)?;
                        Ok(Boolean(is_truthy(&result)))
                    };
                }
                _ => {}
            }

            let right_value = eval_expr_ref(env, right)?;

            match op.token_type {
                TokenType::EqualEqual => Ok(Boolean(is_equal(&left_value, &right_value))),
                TokenType::BangEqual => Ok(Boolean(!is_equal(&left_value, &right_value))),

                _ => {
                    if let Value::Number(left) = left_value
                        && let Value::Number(right) = right_value
                    {
                        match &op.token_type {
                            Plus => Ok(Value::Number(left + right)),
                            TokenType::Minus => Ok(Value::Number(left - right)),
                            TokenType::Star => Ok(Value::Number(left * right)),
                            TokenType::Slash => {
                                if right == 0f64 {
                                    return Err(RuntimeError::EvaluationError(
                                        String::from("Division by Zero!"),
                                        op.clone(),
                                    ));
                                }
                                Ok(Value::Number(left / right))
                            }
                            TokenType::Greater => Ok(Boolean(left > right)),
                            TokenType::GreaterEqual => Ok(Boolean(left >= right)),
                            TokenType::Less => Ok(Boolean(left < right)),
                            TokenType::LessEqual => Ok(Boolean(left <= right)),
                            _other => Err(IncorrectOperator(op.clone())),
                        }
                    } else if matches!(&left_value, Str(_)) || matches!(&right_value, Str(_)) {
                        match &op.token_type {
                            Plus => Ok(Str(format!("{left_value}{right_value}"))),
                            _other => Err(IncorrectOperator(op.clone())),
                        }
                    } else {
                        Err(IncorrectType(left_value, op.clone()))
                    }
                }
            }
        }

        Expr::Ternary {
            predicate,
            left,
            right,
        } => {
            let predicate_result = eval_expr_ref(env, predicate)?;
            if is_truthy(&predicate_result) {
                eval_expr_ref(env, left)
            } else {
                eval_expr_ref(env, right)
            }
        }
        Expr::Unary { op, right } => {
            let right_value = eval_expr_ref(env, right)?;
            match op.token_type {
                TokenType::Bang => Ok(Boolean(!is_truthy(&right_value))),
                TokenType::Minus => {
                    if let Value::Number(value) = right_value {
                        return Ok(Value::Number(value.neg()));
                    }
                    Err(IncorrectType(right_value, op.clone()))
                }
                _ => Err(IncorrectOperator(op.clone())),
            }
        }
        Expr::Grouping { expr } => eval_expr_ref(env, expr),
        Expr::MissingLeftOperand { token } => {
            let msg = format!("Missing left operand for token {token}");
            Err(RuntimeError::EvaluationError(msg, token.clone()))
        }
        Expr::IdentifierExpression(ident_expr) => eval_identifier(env, ident_expr),
        Expr::CallableExpression {
            callee,
            paren,
            args,
        } => {
            let callee = eval_expr_ref(env, callee)?;
            let args = args
                .iter()
                .map(|arg| eval_expr_ref(env, arg))
                .collect::<Result<Vec<_>, _>>()?;
            if let CallableValue(fun) = callee {
                if args.len() as u8 != fun.get_arity() {
                    return Err(RuntimeError::EvaluationError(
                        format!(
                            "Expected {:?} arguments but got {:?}",
                            fun.get_arity(),
                            args.len()
                        ),
                        paren.clone(),
                    ));
                }
                fun.call(args)
            } else if let ClassValue(class) = callee {
                if args.len() as u8 != class.get_arity() {
                    return Err(RuntimeError::EvaluationError(
                        format!(
                            "Expected {:?} arguments but got {:?}",
                            class.get_arity(),
                            args.len()
                        ),
                        paren.clone(),
                    ));
                }
                class.call(args)
            } else {
                Err(RuntimeError::EvaluationError(
                    format!("{:?} is not callable", callee),
                    paren.clone(),
                ))
            }
        }
        Expr::FunctionExpression { args, body, token } => Ok(CallableValue(Rc::new(LoxFunction {
            block: body.clone(),
            name: token.to_owned(),
            params: args.iter().map(|arg| arg.lexeme.clone()).collect(),
            env: Env::from_env(env),
            this: None,
            function_type: FunctionType::Anon,
        }))),
        Expr::GetProperty { name, object } => {
            let expr_value = eval_expr_ref(env, object)?;
            match expr_value {
                Value::ClassInstance(instance) => ClassInstance::get(&instance, name),
                ClassValue(class) => {
                    if let Some(method) = class.static_methods.get(&name.lexeme) {
                        Ok(CallableValue(Rc::new(method.to_owned())))
                    } else {
                        Err(RuntimeError::EvaluationError(
                            format!("Static method does not exist on {:?}", class.name),
                            name.to_owned(),
                        ))
                    }
                }
                _ => Err(RuntimeError::EvaluationError(
                    format!("Cannot get property from {:?}", expr_value),
                    name.to_owned(),
                )),
            }
        }
        Expr::SetProperty {
            name,
            object,
            value,
        } => {
            let target_object = eval_expr_ref(env, object)?;
            if let Value::ClassInstance(class_instance) = target_object {
                let value = eval_expr_ref(env, value)?;
                class_instance.borrow_mut().set(name, value.clone());
                Ok(value)
            } else {
                Err(RuntimeError::EvaluationError(
                    format!("Cannot get property from {:?}", target_object),
                    name.to_owned(),
                ))
            }
        }
        Expr::This(token) => {
            if let Some(value) = Env::get(env, &token.lexeme) {
                Ok(value)
            } else {
                Err(RuntimeError::IdentifierNotFound(token.to_owned()))
            }
        }
        Expr::Super(identifier) => {
            if let Some(target_class) = Env::get(env, "super")
                && let ClassValue(class) = target_class
                && let Some(method) = class.get(&identifier.token)
                && let Some(this_instance) = Env::get(env, "this")
                && let Value::ClassInstance(instance) = this_instance
            {
                return ClassInstance::bind(&instance, method);
            }
            Err(RuntimeError::EvaluationError(
                "Superclass or its property not found".to_owned(),
                identifier.token.to_owned(),
            ))
        }
    }
}

fn eval_identifier(env: &EnvRef, ident_expr: &IdentifierExpr) -> Result<Value, RuntimeError> {
    if let Some(identifier_value) = Env::get_at(env, &ident_expr.token.lexeme, &ident_expr.hops) {
        if identifier_value == Undefined {
            Err(IdentifierNotInitialized(ident_expr.token.clone()))
        } else {
            Ok(identifier_value)
        }
    } else {
        Err(RuntimeError::IdentifierNotFound(ident_expr.token.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rlox::parser::tests::parse_ok;
    use crate::rlox::parser::{
        Block,
        Expr::{Binary, MissingLeftOperand, SyntaxLiteral, Ternary, Unary},
        Literal,
    };
    use crate::rlox::token::TokenType::{
        And, Bang, Colon, Comma, Dot, Equal, Greater, GreaterEqual, If, LeftParen, Less, Minus, Or,
        Plus, Question, Semicolon, Slash, Star, While,
    };
    use crate::rlox::token::{Token, TokenType};

    fn eval_ok(input: &str) -> Value {
        let mut env = Env::new_global();
        eval_expr(&mut env, parse_ok(input))
            .unwrap_or_else(|e| panic!("eval failed for {input:?}: {e}"))
    }

    fn eval_parse(input: &str) -> Result<Value, RuntimeError> {
        let env = Env::new_global();
        eval_expr(&env, parse_ok(input))
    }

    fn eval_expr_ok(expr: Expr) -> Value {
        let env = Env::new_global();
        eval_expr(&env, expr).unwrap_or_else(|e| panic!("eval failed: {e}"))
    }

    fn get_type_name(value: &Value) -> &'static str {
        match value {
            Value::Number(_) => "number",
            Str(_) => "string",
            Boolean(_) => "boolean",
            Value::Nil => "nil",
            Undefined => "undefined",
            CallableValue(_) => "callable",
            Value::ClassInstance(_) => "class_instance",
            ClassValue(_) => "class",
        }
    }

    fn assert_incorrect_type(result: Result<Value, RuntimeError>, expected_type: &str) {
        match result {
            Err(IncorrectType(value, _)) => {
                assert_eq!(get_type_name(&value), expected_type);
            }
            Err(other) => panic!("expected IncorrectType, got {other:?}"),
            Ok(value) => panic!("expected type error, got value {value:?}"),
        }
    }

    fn assert_incorrect_type_for(input: &str, expected_type: &str) {
        assert_incorrect_type(eval_parse(input), expected_type);
    }

    fn assert_incorrect_type_expr(expr: Expr, expected_type: &str) {
        let env = Env::new_global();
        assert_incorrect_type(eval_expr(&env, expr), expected_type);
    }

    fn assert_incorrect_operator(result: Result<Value, RuntimeError>, expected: TokenType) {
        match result {
            Err(IncorrectOperator(op)) => assert_eq!(op.token_type, expected),
            Err(other) => panic!("expected IncorrectOperand, got {other:?}"),
            Ok(value) => panic!("expected operator error, got value {value:?}"),
        }
    }

    fn assert_incorrect_operator_expr(expr: Expr, expected: TokenType) {
        let mut env = Env::new_global();
        assert_incorrect_operator(eval_expr(&mut env, expr), expected);
    }

    fn token(token_type: TokenType) -> Token {
        Token::new(token_type, String::new(), 1)
    }

    fn lit_number(n: u64) -> Expr {
        SyntaxLiteral(Literal::Number(n))
    }

    fn lit_float(n: f64) -> Expr {
        SyntaxLiteral(Literal::FloatNumber(n))
    }

    fn lit_string(s: &str) -> Expr {
        SyntaxLiteral(Literal::StringL(s.to_string()))
    }

    fn binary(left: Expr, op: TokenType, right: Expr) -> Expr {
        Binary {
            left: Box::new(left),
            op: token(op),
            right: Box::new(right),
        }
    }

    fn unary(op: TokenType, right: Expr) -> Expr {
        Unary {
            op: token(op),
            right: Box::new(right),
        }
    }
    fn assert_number(value: Value, expected: f64) {
        match value {
            Value::Number(n) => assert!(
                (n - expected).abs() < f64::EPSILON,
                "expected {expected}, got {n}"
            ),
            other => panic!("expected number {expected}, got {other:?}"),
        }
    }

    fn assert_bool(value: Value, expected: bool) {
        assert_eq!(value, Value::Boolean(expected));
    }

    fn assert_str(value: Value, expected: &str) {
        assert_eq!(value, Value::Str(expected.to_string()));
    }

    fn assert_nil(value: Value) {
        assert_eq!(value, Value::Nil);
    }

    mod literals {
        use super::*;

        #[test]
        fn integer() {
            assert_number(eval_ok("42"), 42.0);
        }

        #[test]
        fn zero() {
            assert_number(eval_ok("0"), 0.0);
        }

        #[test]
        fn float() {
            assert_number(eval_ok("3.15"), 3.15);
        }

        #[test]
        fn string() {
            assert_str(eval_ok("\"hello\""), "hello");
        }

        #[test]
        fn empty_string() {
            assert_str(eval_ok("\"\""), "");
        }

        #[test]
        fn true_literal() {
            assert_bool(eval_ok("true"), true);
        }

        #[test]
        fn false_literal() {
            assert_bool(eval_ok("false"), false);
        }

        #[test]
        fn nil_literal() {
            assert_nil(eval_ok("nil"));
        }

        #[test]
        fn large_integer() {
            assert_number(eval_ok("18446744073709551615"), 18446744073709551615.0);
        }
    }

    mod arithmetic {
        use super::*;

        #[test]
        fn addition() {
            assert_number(eval_ok("1 + 2"), 3.0);
        }

        #[test]
        fn subtraction() {
            assert_number(eval_ok("5 - 3"), 2.0);
        }

        #[test]
        fn multiplication() {
            assert_number(eval_ok("3 * 4"), 12.0);
        }

        #[test]
        fn division() {
            assert_number(eval_ok("8 / 2"), 4.0);
        }

        #[test]
        fn chained_addition_is_left_associative() {
            assert_number(eval_ok("1 + 2 + 3"), 6.0);
        }

        #[test]
        fn multiplication_binds_tighter_than_addition() {
            assert_number(eval_ok("1 + 2 * 3"), 7.0);
        }

        #[test]
        fn parentheses_override_precedence() {
            assert_number(eval_ok("(1 + 2) * 3"), 9.0);
        }

        #[test]
        fn float_arithmetic() {
            assert_number(eval_ok("1.5 + 2"), 3.5);
        }

        #[test]
        fn float_multiplication() {
            assert_number(eval_ok("2.5 * 2"), 5.0);
        }

        #[test]
        fn negative_via_unary_minus() {
            assert_number(eval_ok("-5"), -5.0);
        }

        #[test]
        fn double_negation() {
            assert_number(eval_ok("--3"), 3.0);
        }

        #[test]
        fn subtraction_produces_negative() {
            assert_number(eval_ok("3 - 10"), -7.0);
        }

        #[test]
        fn division_by_zero_returns_error() {
            let err = eval_parse("1 / 0").unwrap_err();
            assert_eq!(err.to_string(), "\"Division by Zero!\"");
        }

        #[test]
        fn zero_divided_by_zero_returns_error() {
            let err = eval_parse("0 / 0").unwrap_err();
            assert_eq!(err.to_string(), "\"Division by Zero!\"");
        }
    }

    mod comparison {
        use super::*;

        #[test]
        fn less_than() {
            assert_bool(eval_ok("1 < 2"), true);
        }

        #[test]
        fn less_than_false() {
            assert_bool(eval_ok("2 < 1"), false);
        }

        #[test]
        fn less_equal_true_when_equal() {
            assert_bool(eval_ok("2 <= 2"), true);
        }

        #[test]
        fn less_equal_false_when_greater() {
            assert_bool(eval_ok("3 <= 2"), false);
        }

        #[test]
        fn greater_than() {
            assert_bool(eval_ok("3 > 2"), true);
        }

        #[test]
        fn greater_equal_true_when_equal() {
            assert_bool(eval_ok("5 >= 5"), true);
        }

        #[test]
        fn greater_equal_false_when_less() {
            assert_bool(eval_ok("1 >= 2"), false);
        }

        #[test]
        fn comparison_with_floats() {
            assert_bool(eval_ok("1.5 < 2.0"), true);
        }

        #[test]
        fn comparison_respects_arithmetic_precedence() {
            assert_bool(eval_ok("1 + 2 < 5"), true);
        }
    }

    mod equality {
        use super::*;
        use crate::rlox::eval::TokenType::EqualEqual;

        #[test]
        fn equal_numbers_via_manual_token() {
            let expr = binary(lit_number(1), EqualEqual, lit_number(1));
            assert_bool(eval_expr_ok(expr), true);
        }

        #[test]
        fn unequal_numbers_via_manual_token() {
            let expr = binary(lit_number(1), EqualEqual, lit_number(2));
            assert_bool(eval_expr_ok(expr), false);
        }

        #[test]
        fn equal_strings_via_manual_token() {
            let expr = binary(lit_string("a"), EqualEqual, lit_string("a"));
            assert_bool(eval_expr_ok(expr), true);
        }

        #[test]
        fn unequal_strings_via_manual_token() {
            let expr = binary(lit_string("a"), EqualEqual, lit_string("b"));
            assert_bool(eval_expr_ok(expr), false);
        }

        #[test]
        fn nil_equals_nil_via_manual_token() {
            let expr = binary(
                SyntaxLiteral(Literal::Nil),
                EqualEqual,
                SyntaxLiteral(Literal::Nil),
            );
            assert_bool(eval_expr_ok(expr), true);
        }

        #[test]
        fn number_not_equal_to_string_via_manual_token() {
            let expr = binary(lit_number(1), EqualEqual, lit_string("1"));
            assert_bool(eval_expr_ok(expr), false);
        }

        #[test]
        fn boolean_equality_via_manual_token() {
            let expr = binary(
                SyntaxLiteral(Literal::True),
                EqualEqual,
                SyntaxLiteral(Literal::True),
            );
            assert_bool(eval_expr_ok(expr), true);
        }

        #[test]
        fn parsed_double_equal() {
            assert_bool(eval_ok("1 == 1"), true);
            assert_bool(eval_ok("1 == 2"), false);
        }

        #[test]
        fn parsed_bang_equal() {
            assert_bool(eval_ok("1 != 2"), true);
            assert_bool(eval_ok("1 != 1"), false);
        }

        #[test]
        fn parsed_equality_across_types_is_false() {
            assert_bool(eval_ok("1 == \"1\""), false);
            assert_bool(eval_ok("nil == 1"), false);
        }
    }

    mod string_concat {
        use super::*;

        #[test]
        fn concatenates_two_strings() {
            assert_str(eval_ok("\"foo\" + \"bar\""), "foobar");
        }

        #[test]
        fn concatenates_with_empty_string() {
            assert_str(eval_ok("\"\" + \"x\""), "x");
        }

        #[test]
        fn concatenates_multiple_strings() {
            assert_str(eval_ok("\"a\" + \"b\" + \"c\""), "abc");
        }
    }

    mod unary {
        use super::*;
        use crate::rlox::token::TokenType::EqualEqual;

        #[test]
        fn not_true_is_false() {
            assert_bool(eval_ok("!true"), false);
        }

        #[test]
        fn not_false_is_true() {
            assert_bool(eval_ok("!false"), true);
        }

        #[test]
        fn not_nil_is_true() {
            assert_bool(eval_ok("!nil"), true);
        }

        #[test]
        fn not_zero_is_false_because_zero_is_truthy() {
            assert_bool(eval_ok("!0"), false);
        }

        #[test]
        fn not_empty_string_is_false_because_strings_are_truthy() {
            assert_bool(eval_ok("!\"\""), false);
        }

        #[test]
        fn not_non_zero_number_is_false() {
            assert_bool(eval_ok("!42"), false);
        }

        #[test]
        fn double_not() {
            assert_bool(eval_ok("!!true"), true);
        }

        #[test]
        fn negate_number() {
            assert_number(eval_ok("-42"), -42.0);
        }

        #[test]
        fn negate_float() {
            assert_number(eval_ok("-3.5"), -3.5);
        }

        #[test]
        fn negate_negative_number() {
            assert_number(eval_ok("--7"), 7.0);
        }

        #[test]
        fn not_binds_tighter_than_equality_via_manual_token() {
            let expr = binary(
                unary(Bang, SyntaxLiteral(True)),
                EqualEqual,
                SyntaxLiteral(False),
            );
            assert_bool(eval_expr_ok(expr), true);
        }

        #[test]
        fn not_binds_tighter_than_equality() {
            assert_bool(eval_ok("!true == false"), true);
        }

        #[test]
        fn unary_minus_binds_tighter_than_multiplication() {
            assert_number(eval_ok("-2 * 3"), -6.0);
        }
    }

    mod logical {
        use super::*;
        use crate::rlox::parser::tests::parse_statement_ok;

        #[test]
        fn boolean_operands_produce_boolean_results() {
            assert_bool(eval_ok("true and true"), true);
            assert_bool(eval_ok("true and false"), false);
            assert_bool(eval_ok("false or true"), true);
            assert_bool(eval_ok("false or false"), false);
        }

        #[test]
        fn truthy_operands_still_produce_booleans() {
            assert_bool(eval_ok("1 and 2"), true);
            assert_bool(eval_ok("nil and 2"), false);
            assert_bool(eval_ok("nil or \"value\""), true);
            assert_bool(eval_ok("false or nil"), false);
        }

        #[test]
        fn zero_and_empty_string_are_truthy() {
            assert_bool(eval_ok("0 and \"\""), true);
            assert_bool(eval_ok("0 or nil"), true);
        }

        #[test]
        fn and_binds_tighter_than_or() {
            assert_bool(eval_ok("true or false and false"), true);
            assert_bool(eval_ok("false or true and false"), false);
        }

        #[test]
        fn equality_binds_tighter_than_logical_operators() {
            assert_bool(eval_ok("1 == 1 and 2 != 3"), true);
            assert_bool(eval_ok("1 == 2 or 2 == 2"), true);
        }

        #[test]
        fn logical_expression_can_be_a_ternary_predicate() {
            assert_number(eval_ok("false or true ? 1 : 2"), 1.0);
            assert_number(eval_ok("true and nil ? 1 : 2"), 2.0);
        }

        #[test]
        fn or_short_circuits_truthy_left_operand() {
            assert_bool(eval_ok("true or missing"), true);
            assert_bool(eval_ok("1 or (1 / 0)"), true);
        }

        #[test]
        fn and_short_circuits_falsey_left_operand() {
            assert_bool(eval_ok("false and missing"), false);
            assert_bool(eval_ok("nil and (1 / 0)"), false);
        }

        #[test]
        fn evaluates_right_operand_when_required() {
            assert!(matches!(
                eval_parse("false or missing"),
                Err(RuntimeError::IdentifierNotFound(_))
            ));
            assert!(matches!(
                eval_parse("true and missing"),
                Err(RuntimeError::IdentifierNotFound(_))
            ));
        }

        #[test]
        fn short_circuit_skips_assignment_side_effects() {
            let env = Env::new_global();
            eval_statement(&env, parse_statement_ok("var x = 0;")).unwrap();

            assert_bool(eval_expr(&env, parse_ok("true or (x = 1)")).unwrap(), true);
            assert_bool(
                eval_expr(&env, parse_ok("false and (x = 2)")).unwrap(),
                false,
            );
            assert_number(eval_expr(&env, parse_ok("x")).unwrap(), 0.0);
        }

        #[test]
        fn required_right_operand_keeps_assignment_side_effects() {
            let env = Env::new_global();
            eval_statement(&env, parse_statement_ok("var x = 0;")).unwrap();

            assert_bool(eval_expr(&env, parse_ok("false or (x = 1)")).unwrap(), true);
            assert_number(eval_expr(&env, parse_ok("x")).unwrap(), 1.0);
        }
    }

    mod if_statement {
        use super::*;
        use crate::rlox::parser::tests::parse_statement_ok;

        fn expression_statement(input: &str) -> Statement {
            Statement::ExprStatement(parse_ok(input))
        }

        fn if_statement(
            condition: &str,
            then_branch: Statement,
            else_branch: Option<Statement>,
        ) -> Statement {
            Statement::IfStatement {
                expr: parse_ok(condition),
                then: Box::new(then_branch),
                else_stmnt: else_branch.map(Box::new),
            }
        }

        fn eval_if(statement: Statement) -> Result<Option<Value>, RuntimeError> {
            eval_statement(&Env::new_global(), statement).map(|flow| match flow {
                Normal(value) => value,
                Break(_) => panic!("expected normal execution, got break"),
                ExecFlow::Return(_) => panic!("expected normal execution, got return"),
            })
        }

        #[test]
        fn truthy_condition_evaluates_then_branch() {
            let statement = if_statement(
                "true",
                expression_statement("1"),
                Some(expression_statement("2")),
            );

            assert_eq!(eval_if(statement).unwrap(), Some(Value::Number(1.0)));
        }

        #[test]
        fn falsey_condition_evaluates_else_branch() {
            let statement = if_statement(
                "false",
                expression_statement("1"),
                Some(expression_statement("2")),
            );

            assert_eq!(eval_if(statement).unwrap(), Some(Value::Number(2.0)));
        }

        #[test]
        fn false_condition_without_else_returns_no_value() {
            let statement = if_statement("false", expression_statement("1"), None);

            assert_eq!(eval_if(statement).unwrap(), None);
        }

        #[test]
        fn conditions_use_lox_truthiness() {
            let nil_condition = if_statement(
                "nil",
                expression_statement("1"),
                Some(expression_statement("2")),
            );
            let zero_condition = if_statement(
                "0",
                expression_statement("1"),
                Some(expression_statement("2")),
            );

            assert_eq!(eval_if(nil_condition).unwrap(), Some(Value::Number(2.0)));
            assert_eq!(eval_if(zero_condition).unwrap(), Some(Value::Number(1.0)));
        }

        #[test]
        fn unselected_branch_is_not_evaluated() {
            let true_statement = if_statement(
                "true",
                expression_statement("1"),
                Some(expression_statement("missing")),
            );
            let false_statement = if_statement(
                "false",
                expression_statement("missing"),
                Some(expression_statement("2")),
            );

            assert_eq!(eval_if(true_statement).unwrap(), Some(Value::Number(1.0)));
            assert_eq!(eval_if(false_statement).unwrap(), Some(Value::Number(2.0)));
        }

        #[test]
        fn selected_branch_propagates_runtime_error() {
            let statement = if_statement(
                "true",
                expression_statement("missing"),
                Some(expression_statement("2")),
            );

            assert!(matches!(
                eval_if(statement),
                Err(RuntimeError::IdentifierNotFound(_))
            ));
        }

        #[test]
        fn nested_if_returns_selected_inner_branch() {
            let inner = if_statement(
                "false",
                expression_statement("1"),
                Some(expression_statement("2")),
            );
            let outer = if_statement("true", inner, Some(expression_statement("3")));

            assert_eq!(eval_if(outer).unwrap(), Some(Value::Number(2.0)));
        }

        #[test]
        fn selected_block_branch_returns_no_value() {
            let statement = if_statement(
                "true",
                parse_statement_ok("{ 1; 2; }"),
                Some(expression_statement("3")),
            );

            assert_eq!(eval_if(statement).unwrap(), None);
        }
    }

    mod while_statement {
        use super::*;
        use crate::rlox::parser::tests::parse_statement_ok;

        fn eval_statement_ok(env: &EnvRef, input: &str) -> Option<Value> {
            match eval_statement(env, parse_statement_ok(input))
                .unwrap_or_else(|e| panic!("evaluation failed for {input:?}: {e}"))
            {
                Normal(value) => value,
                Break(_) => panic!("expected normal execution for {input:?}, got break"),
                ExecFlow::Return(_) => {
                    panic!("expected normal execution for {input:?}, got return")
                }
            }
        }

        fn value_of(env: &EnvRef, identifier: &str) -> Value {
            eval_expr(env, parse_ok(identifier))
                .unwrap_or_else(|e| panic!("lookup failed for {identifier:?}: {e}"))
        }

        #[test]
        fn false_condition_skips_body_and_returns_no_value() {
            let env = Env::new_global();

            let result = eval_statement_ok(&env, "while (false) missing;");

            assert_eq!(result, None);
        }

        #[test]
        fn nil_condition_skips_body() {
            let env = Env::new_global();

            let result = eval_statement_ok(&env, "while (nil) missing;");

            assert_eq!(result, None);
        }

        #[test]
        fn repeats_body_until_condition_becomes_false() {
            let env = Env::new_global();
            eval_statement_ok(&env, "var i = 0;");

            let result = eval_statement_ok(&env, "while (i < 3) i = i + 1;");

            assert_eq!(result, None);
            assert_number(value_of(&env, "i"), 3.0);
            assert_eq!(eval_statement_ok(&env, "i;"), Some(Value::Number(3.0)));
        }

        #[test]
        fn executes_every_statement_in_block_body() {
            let env = Env::new_global();
            eval_statement_ok(&env, "var i = 1;");
            eval_statement_ok(&env, "var sum = 0;");

            let result = eval_statement_ok(&env, "while (i <= 3) { sum = sum + i; i = i + 1; }");

            assert_eq!(result, None);
            assert_number(value_of(&env, "sum"), 6.0);
            assert_number(value_of(&env, "i"), 4.0);
        }

        #[test]
        fn condition_uses_lox_truthiness_and_is_reevaluated() {
            let env = Env::new_global();
            eval_statement_ok(&env, "var condition = 0;");

            let result = eval_statement_ok(&env, "while (condition) condition = false;");

            assert_eq!(result, None);
            assert_bool(value_of(&env, "condition"), false);
        }

        #[test]
        fn supports_nested_loops() {
            let env = Env::new_global();
            eval_statement_ok(&env, "var outer = 0;");
            eval_statement_ok(&env, "var count = 0;");

            let result = eval_statement_ok(
                &env,
                "while (outer < 3) {
                    var inner = 0;
                    while (inner < 2) {
                        count = count + 1;
                        inner = inner + 1;
                    }
                    outer = outer + 1;
                }",
            );

            assert_eq!(result, None);
            assert_number(value_of(&env, "count"), 6.0);
            assert_number(value_of(&env, "outer"), 3.0);
        }

        #[test]
        fn block_locals_do_not_escape_loop_body() {
            let env = Env::new_global();
            eval_statement_ok(&env, "var i = 0;");

            let result = eval_statement_ok(&env, "while (i < 2) { var local = i; i = i + 1; }");

            assert_eq!(result, None);
            assert_eq!(Env::get(&env, "local"), None);
            assert_number(value_of(&env, "i"), 2.0);
        }

        #[test]
        fn completed_for_loop_returns_no_value() {
            let env = Env::new_global();

            let result = eval_statement_ok(&env, "for (var i = 0; i < 3; i = i + 1) i;");

            assert_eq!(result, None);
        }

        #[test]
        fn condition_runtime_error_is_propagated() {
            let env = Env::new_global();
            let result = eval_statement(&env, parse_statement_ok("while (missing) 1;"));

            assert!(matches!(result, Err(RuntimeError::IdentifierNotFound(_))));
        }

        #[test]
        fn body_runtime_error_is_propagated() {
            let env = Env::new_global();
            let result = eval_statement(&env, parse_statement_ok("while (true) missing;"));

            assert!(matches!(result, Err(RuntimeError::IdentifierNotFound(_))));
        }
    }

    mod block_statement {
        use super::*;
        use crate::rlox::parser::tests::parse_statement_ok;

        fn eval_statement_ok(env: &EnvRef, input: &str) -> Option<Value> {
            match eval_statement(env, parse_statement_ok(input))
                .unwrap_or_else(|e| panic!("evaluation failed for {input:?}: {e}"))
            {
                Normal(value) => value,
                Break(_) => panic!("expected normal execution for {input:?}, got break"),
                ExecFlow::Return(_) => {
                    panic!("expected normal execution for {input:?}, got return")
                }
            }
        }

        fn value_of(env: &EnvRef, identifier: &str) -> Value {
            eval_expr(env, parse_ok(identifier))
                .unwrap_or_else(|e| panic!("lookup failed for {identifier:?}: {e}"))
        }

        #[test]
        fn empty_block_returns_no_value() {
            let result = eval_statement_ok(&Env::new_global(), "{}");

            assert_eq!(result, None);
        }

        #[test]
        fn last_expression_is_not_the_block_value() {
            let result = eval_statement_ok(&Env::new_global(), "{ 1; 2; }");

            assert_eq!(result, None);
        }

        #[test]
        fn last_declaration_is_not_the_block_value() {
            let result = eval_statement_ok(&Env::new_global(), "{ var x = 1; }");

            assert_eq!(result, None);
        }

        #[test]
        fn nested_block_returns_no_value() {
            let result = eval_statement_ok(&Env::new_global(), "{ { 1; } 2; }");

            assert_eq!(result, None);
        }

        #[test]
        fn completed_block_still_applies_side_effects() {
            let env = Env::new_global();
            eval_statement_ok(&env, "var x = 1;");

            let result = eval_statement_ok(&env, "{ x = 2; 3; }");

            assert_eq!(result, None);
            assert_number(value_of(&env, "x"), 2.0);
        }

        #[test]
        fn block_containing_while_returns_no_value() {
            let env = Env::new_global();
            eval_statement_ok(&env, "var i = 0;");

            let result = eval_statement_ok(&env, "{ while (i < 2) i = i + 1; i; }");

            assert_eq!(result, None);
            assert_number(value_of(&env, "i"), 2.0);
        }
    }

    mod break_statement {
        use super::*;
        use crate::rlox::parser::tests::parse_statement_ok;

        fn evaluate(env: &EnvRef, input: &str) -> Result<ExecFlow, RuntimeError> {
            eval_statement(env, parse_statement_ok(input))
        }

        fn value_of(env: &EnvRef, identifier: &str) -> Value {
            eval_expr(env, parse_ok(identifier))
                .unwrap_or_else(|e| panic!("lookup failed for {identifier:?}: {e}"))
        }

        fn break_statement() -> Statement {
            Statement::BreakStatement(Token::new(TokenType::Break, "break".to_string(), 1))
        }

        #[test]
        fn break_statement_produces_break_flow() {
            let result = eval_statement(&Env::new_global(), break_statement());

            let Ok(Break(token)) = result else {
                panic!("expected break flow");
            };
            assert_eq!(token.token_type, TokenType::Break);
            assert_eq!(token.lexeme, "break");
        }

        #[test]
        fn block_propagates_break_and_skips_remaining_statements() {
            let env = Env::new_global();
            evaluate(&env, "var value = 0;").unwrap();
            let statement = Statement::BlockStatement(Block {
                statements: vec![
                    break_statement(),
                    Statement::ExprStatement(parse_ok("value = 1")),
                ],
            });

            let result = eval_statement(&env, statement);

            assert!(matches!(result, Ok(Break(token)) if token.lexeme == "break"));
            assert_number(value_of(&env, "value"), 0.0);
        }

        #[test]
        fn selected_if_branch_propagates_break() {
            let statement = Statement::IfStatement {
                expr: SyntaxLiteral(True),
                then: Box::new(break_statement()),
                else_stmnt: None,
            };

            let result = eval_statement(&Env::new_global(), statement);

            assert!(matches!(result, Ok(Break(token)) if token.lexeme == "break"));
        }

        #[test]
        fn unselected_break_branch_does_not_interrupt_execution() {
            let statement = Statement::IfStatement {
                expr: SyntaxLiteral(False),
                then: Box::new(break_statement()),
                else_stmnt: Some(Box::new(Statement::ExprStatement(parse_ok("42")))),
            };

            let result = eval_statement(&Env::new_global(), statement);

            assert!(matches!(
                result,
                Ok(Normal(Some(Value::Number(number)))) if number == 42.0
            ));
        }

        #[test]
        fn false_loop_does_not_execute_break() {
            let result = evaluate(&Env::new_global(), "while (false) break;");
            assert!(matches!(result, Ok(Normal(None))));
        }

        #[test]
        fn while_consumes_break_flow() {
            let result = evaluate(&Env::new_global(), "while (true) break;");

            assert!(matches!(result, Ok(Normal(None))));
        }

        #[test]
        fn break_skips_rest_of_loop_body() {
            let env = Env::new_global();
            evaluate(&env, "var value = 0;").unwrap();

            let result = evaluate(
                &env,
                "while (true) { value = value + 1; break; value = 99; }",
            );

            assert!(matches!(result, Ok(Normal(None))));
            assert_number(value_of(&env, "value"), 1.0);
        }

        #[test]
        fn nested_break_exits_only_innermost_loop() {
            let env = Env::new_global();
            evaluate(&env, "var outer = 0;").unwrap();
            evaluate(&env, "var completed = 0;").unwrap();

            let result = evaluate(
                &env,
                "while (outer < 3) {
                    while (true) break;
                    completed = completed + 1;
                    outer = outer + 1;
                }",
            );

            assert!(matches!(result, Ok(Normal(None))));
            assert_number(value_of(&env, "completed"), 3.0);
            assert_number(value_of(&env, "outer"), 3.0);
        }

        #[test]
        fn break_in_for_loop_skips_increment() {
            let env = Env::new_global();
            evaluate(&env, "var i = 0;").unwrap();

            let result = evaluate(&env, "for (; i < 3; i = i + 1) break;");

            assert!(matches!(result, Ok(Normal(None))));
            assert_number(value_of(&env, "i"), 0.0);
        }

        #[test]
        fn runtime_error_before_break_is_not_suppressed() {
            let result = evaluate(&Env::new_global(), "while (true) { missing; break; }");

            assert!(matches!(result, Err(RuntimeError::IdentifierNotFound(_))));
        }
    }

    mod grouping {
        use super::*;

        #[test]
        fn grouping_preserves_value() {
            assert_number(eval_ok("(42)"), 42.0);
        }

        #[test]
        fn nested_grouping() {
            assert_number(eval_ok("((10))"), 10.0);
        }

        #[test]
        fn grouping_affects_precedence() {
            assert_number(eval_ok("2 * (3 + 4)"), 14.0);
        }
    }

    mod complex {
        use super::*;
        use crate::rlox::token::TokenType::EqualEqual;

        #[test]
        fn mixed_arithmetic_and_comparison() {
            assert_bool(eval_ok("(1 + 2) * -3 < 10"), true);
        }

        #[test]
        fn deeply_nested_expression() {
            assert_number(eval_ok("((1 + 2) * (4 - 1)) / 3"), 3.0);
        }

        #[test]
        fn string_and_nil_equality_via_manual_token() {
            let expr = binary(lit_string("a"), EqualEqual, SyntaxLiteral(Literal::Nil));
            assert_bool(eval_expr_ok(expr), false);
        }
    }

    mod unimplemented {
        use super::*;

        #[test]
        fn ternary_expression() {
            let expr = Ternary {
                predicate: Box::new(SyntaxLiteral(Literal::True)),
                left: Box::new(lit_number(1)),
                right: Box::new(lit_number(2)),
            };
            assert_eq!(eval_expr_ok(expr), Value::Number(1.0));
        }
    }

    mod invalid_operators {
        use super::*;

        mod binary {
            use super::*;

            #[test]
            fn bang_between_numbers() {
                let expr = binary(lit_number(1), Bang, lit_number(2));
                assert_incorrect_operator_expr(expr, Bang);
            }

            #[test]
            fn comma_between_numbers() {
                let expr = binary(lit_number(1), Comma, lit_number(2));
                assert_incorrect_operator_expr(expr, Comma);
            }

            #[test]
            fn left_paren_between_numbers() {
                let expr = binary(lit_number(1), LeftParen, lit_number(2));
                assert_incorrect_operator_expr(expr, LeftParen);
            }

            #[test]
            fn question_between_numbers() {
                let expr = binary(lit_number(1), Question, lit_number(2));
                assert_incorrect_operator_expr(expr, Question);
            }

            #[test]
            fn colon_between_numbers() {
                let expr = binary(lit_number(1), Colon, lit_number(2));
                assert_incorrect_operator_expr(expr, Colon);
            }

            #[test]
            fn dot_between_numbers() {
                let expr = binary(lit_number(1), Dot, lit_number(2));
                assert_incorrect_operator_expr(expr, Dot);
            }

            #[test]
            fn semicolon_between_numbers() {
                let expr = binary(lit_number(1), Semicolon, lit_number(2));
                assert_incorrect_operator_expr(expr, Semicolon);
            }

            #[test]
            fn if_keyword_between_numbers() {
                let expr = binary(lit_number(1), If, lit_number(2));
                assert_incorrect_operator_expr(expr, If);
            }

            #[test]
            fn while_keyword_between_numbers() {
                let expr = binary(lit_number(1), While, lit_number(2));
                assert_incorrect_operator_expr(expr, While);
            }
        }

        mod unary {
            use super::*;

            #[test]
            fn plus_on_number() {
                let expr = unary(Plus, lit_number(5));
                assert_incorrect_operator_expr(expr, Plus);
            }

            #[test]
            fn star_on_number() {
                let expr = unary(Star, lit_number(5));
                assert_incorrect_operator_expr(expr, Star);
            }

            #[test]
            fn slash_on_number() {
                let expr = unary(Slash, lit_number(5));
                assert_incorrect_operator_expr(expr, Slash);
            }

            #[test]
            fn equal_on_number() {
                let expr = unary(Equal, lit_number(5));
                assert_incorrect_operator_expr(expr, Equal);
            }

            #[test]
            fn less_on_number() {
                let expr = unary(Less, lit_number(5));
                assert_incorrect_operator_expr(expr, Less);
            }

            #[test]
            fn greater_on_number() {
                let expr = unary(Greater, lit_number(5));
                assert_incorrect_operator_expr(expr, Greater);
            }

            #[test]
            fn greater_equal_on_number() {
                let expr = unary(GreaterEqual, lit_number(5));
                assert_incorrect_operator_expr(expr, GreaterEqual);
            }

            #[test]
            fn and_on_number() {
                let expr = unary(And, lit_number(5));
                assert_incorrect_operator_expr(expr, And);
            }

            #[test]
            fn or_on_number() {
                let expr = unary(Or, lit_number(5));
                assert_incorrect_operator_expr(expr, Or);
            }

            #[test]
            fn comma_on_number() {
                let expr = unary(Comma, lit_number(5));
                assert_incorrect_operator_expr(expr, Comma);
            }
        }

        mod operator_placeholder {
            use super::*;

            #[test]
            fn bare_plus_operator() {
                let expr = MissingLeftOperand { token: token(Plus) };
                let mut env = Env::new_global();
                let err = eval_expr(&mut env, expr).unwrap_err();
                assert!(matches!(err, RuntimeError::EvaluationError(_, _)));
            }

            #[test]
            fn bare_minus_operator() {
                let expr = MissingLeftOperand {
                    token: token(Minus),
                };
                let mut env = Env::new_global();
                let err = eval_expr(&mut env, expr).unwrap_err();
                assert!(matches!(err, RuntimeError::EvaluationError(_, _)));
            }

            #[test]
            fn bare_bang_operator() {
                let expr = MissingLeftOperand { token: token(Bang) };
                let mut env = Env::new_global();
                let err = eval_expr(&mut env, expr).unwrap_err();
                assert!(matches!(err, RuntimeError::EvaluationError(_, _)));
            }

            #[test]
            fn bare_star_operator() {
                let expr = MissingLeftOperand { token: token(Star) };
                let mut env = Env::new_global();
                let err = eval_expr(&mut env, expr).unwrap_err();
                assert!(matches!(err, RuntimeError::EvaluationError(_, _)));
            }
        }

        mod error_messages {
            use super::*;

            #[test]
            fn binary_operator_error_message() {
                let expr = binary(lit_number(1), Bang, lit_number(2));
                let mut env = Env::new_global();
                let err = eval_expr(&mut env, expr).unwrap_err();
                assert_eq!(
                    err.to_string(),
                    "Incorrect operator `Token { token_type: Bang, lexeme: \"\", line: 1 }`!"
                );
            }

            #[test]
            fn unary_operator_error_message() {
                let expr = unary(Plus, lit_number(1));
                let mut env = Env::new_global();
                let err = eval_expr(&mut env, expr).unwrap_err();
                assert_eq!(
                    err.to_string(),
                    "Incorrect operator `Token { token_type: Plus, lexeme: \"\", line: 1 }`!"
                );
            }

            #[test]
            fn operator_placeholder_error_message() {
                let expr = MissingLeftOperand { token: token(Star) };
                let env = Env::new_global();
                let err = eval_expr(&env, expr).unwrap_err();
                assert_eq!(
                    err.to_string(),
                    "\"Missing left operand for token  at line 2\""
                );
            }
        }
    }

    mod type_errors {
        use super::*;

        mod addition {
            use super::*;

            #[test]
            fn number_plus_string_converts_to_string() {
                assert_str(eval_ok("1 + \"two\""), "1two");
            }

            #[test]
            fn string_plus_number_converts_to_string() {
                assert_str(eval_ok("\"one\" + 2"), "one2");
            }

            #[test]
            fn string_plus_boolean_converts_to_string() {
                assert_str(eval_ok("\"a\" + true"), "atrue");
            }

            #[test]
            fn boolean_plus_string_converts_to_string() {
                assert_str(eval_ok("true + \"a\""), "truea");
            }

            #[test]
            fn string_plus_nil_converts_to_string() {
                assert_str(eval_ok("\"a\" + nil"), "anil");
            }

            #[test]
            fn nil_plus_string_converts_to_string() {
                assert_str(eval_ok("nil + \"a\""), "nila");
            }

            #[test]
            fn number_plus_string_via_manual_construction() {
                let expr = binary(lit_number(1), Plus, lit_string("x"));
                assert_str(eval_expr_ok(expr), "1x");
            }

            #[test]
            fn number_plus_boolean_is_type_error() {
                assert_incorrect_type_for("1 + true", "number");
            }

            #[test]
            fn boolean_plus_number_is_type_error() {
                assert_incorrect_type_for("false + 1", "boolean");
            }

            #[test]
            fn number_plus_nil_is_type_error() {
                assert_incorrect_type_for("1 + nil", "number");
            }

            #[test]
            fn nil_plus_number_is_type_error() {
                assert_incorrect_type_for("nil + 1", "nil");
            }

            #[test]
            fn boolean_plus_boolean_is_type_error() {
                assert_incorrect_type_for("true + false", "boolean");
            }

            #[test]
            fn nil_plus_nil_is_type_error() {
                assert_incorrect_type_for("nil + nil", "nil");
            }

            #[test]
            fn boolean_plus_nil_is_type_error() {
                assert_incorrect_type_for("true + nil", "boolean");
            }
        }

        mod subtraction {
            use super::*;

            #[test]
            fn string_minus_string() {
                let expr = binary(lit_string("a"), Minus, lit_string("b"));
                assert_incorrect_operator_expr(expr, Minus);
            }

            #[test]
            fn number_minus_string() {
                let expr = binary(lit_number(1), Minus, lit_string("b"));
                assert_incorrect_operator_expr(expr, Minus);
            }

            #[test]
            fn string_minus_number() {
                let expr = binary(lit_string("a"), Minus, lit_number(1));
                assert_incorrect_operator_expr(expr, Minus);
            }

            #[test]
            fn boolean_minus_number() {
                assert_incorrect_type_for("true - 1", "boolean");
            }

            #[test]
            fn number_minus_boolean() {
                assert_incorrect_type_for("1 - false", "number");
            }

            #[test]
            fn nil_minus_number() {
                assert_incorrect_type_for("nil - 1", "nil");
            }

            #[test]
            fn number_minus_nil() {
                assert_incorrect_type_for("1 - nil", "number");
            }

            #[test]
            fn boolean_minus_boolean() {
                assert_incorrect_type_for("true - false", "boolean");
            }
        }

        mod multiplication {
            use super::*;

            #[test]
            fn string_multiplication() {
                let expr = binary(lit_string("a"), Star, lit_string("b"));
                assert_incorrect_operator_expr(expr, Star);
            }

            #[test]
            fn number_times_string() {
                let expr = binary(lit_number(2), Star, lit_string("a"));
                assert_incorrect_operator_expr(expr, Star);
            }

            #[test]
            fn string_times_number() {
                let expr = binary(lit_string("a"), Star, lit_number(2));
                assert_incorrect_operator_expr(expr, Star);
            }

            #[test]
            fn boolean_multiplication() {
                assert_incorrect_type_for("true * false", "boolean");
            }

            #[test]
            fn nil_multiplication() {
                assert_incorrect_type_for("nil * 1", "nil");
            }

            #[test]
            fn number_times_nil() {
                assert_incorrect_type_for("1 * nil", "number");
            }
        }

        mod division {
            use super::*;

            #[test]
            fn string_division() {
                let expr = binary(lit_string("a"), Slash, lit_string("b"));
                assert_incorrect_operator_expr(expr, Slash);
            }

            #[test]
            fn number_divided_by_string() {
                let expr = binary(lit_number(8), Slash, lit_string("b"));
                assert_incorrect_operator_expr(expr, Slash);
            }

            #[test]
            fn string_divided_by_number() {
                let expr = binary(lit_string("a"), Slash, lit_number(2));
                assert_incorrect_operator_expr(expr, Slash);
            }

            #[test]
            fn boolean_division() {
                assert_incorrect_type_for("true / false", "boolean");
            }

            #[test]
            fn nil_division() {
                assert_incorrect_type_for("nil / 1", "nil");
            }

            #[test]
            fn number_divided_by_nil() {
                assert_incorrect_type_for("1 / nil", "number");
            }
        }

        mod comparison {
            use super::*;

            #[test]
            fn string_less_than_string() {
                let expr = binary(lit_string("a"), Less, lit_string("b"));
                assert_incorrect_operator_expr(expr, Less);
            }

            #[test]
            fn number_less_than_string() {
                let expr = binary(lit_number(1), Less, lit_string("2"));
                assert_incorrect_operator_expr(expr, Less);
            }

            #[test]
            fn string_less_than_number() {
                let expr = binary(lit_string("1"), Less, lit_number(2));
                assert_incorrect_operator_expr(expr, Less);
            }

            #[test]
            fn boolean_less_than_number() {
                assert_incorrect_type_for("true < 1", "boolean");
            }

            #[test]
            fn number_less_than_boolean() {
                assert_incorrect_type_for("1 < false", "number");
            }

            #[test]
            fn nil_less_than_number() {
                assert_incorrect_type_for("nil < 1", "nil");
            }

            #[test]
            fn number_less_than_nil() {
                assert_incorrect_type_for("1 < nil", "number");
            }

            #[test]
            fn boolean_less_equal_boolean() {
                assert_incorrect_type_for("true <= false", "boolean");
            }

            #[test]
            fn string_greater_than_number() {
                let expr = binary(lit_string("a"), Greater, lit_number(1));
                assert_incorrect_operator_expr(expr, Greater);
            }

            #[test]
            fn number_greater_equal_string() {
                let expr = binary(lit_number(1), GreaterEqual, lit_string("1"));
                assert_incorrect_operator_expr(expr, GreaterEqual);
            }

            #[test]
            fn comparison_between_number_and_string_via_manual_construction() {
                let expr = binary(lit_number(1), Less, lit_string("2"));
                assert_incorrect_operator_expr(expr, Less);
            }

            #[test]
            fn greater_equal_with_boolean_operands() {
                let expr = binary(
                    SyntaxLiteral(Literal::True),
                    GreaterEqual,
                    SyntaxLiteral(Literal::False),
                );
                assert_incorrect_type_expr(expr, "boolean");
            }

            #[test]
            fn greater_with_nil_operands() {
                let expr = binary(
                    SyntaxLiteral(Literal::Nil),
                    Greater,
                    SyntaxLiteral(Literal::Nil),
                );
                assert_incorrect_type_expr(expr, "nil");
            }
        }

        mod unary_negation {
            use super::*;

            #[test]
            fn negate_boolean() {
                assert_incorrect_type_for("-true", "boolean");
            }

            #[test]
            fn negate_false() {
                assert_incorrect_type_for("-false", "boolean");
            }

            #[test]
            fn negate_nil() {
                assert_incorrect_type_for("-nil", "nil");
            }

            #[test]
            fn negate_string() {
                assert_incorrect_type_for("-\"hello\"", "string");
            }

            #[test]
            fn negate_empty_string() {
                assert_incorrect_type_for("-\"\"", "string");
            }

            #[test]
            fn negate_boolean_via_manual_construction() {
                let expr = unary(Minus, SyntaxLiteral(Literal::True));
                assert_incorrect_type_expr(expr, "boolean");
            }

            #[test]
            fn negate_nil_via_manual_construction() {
                let expr = unary(Minus, SyntaxLiteral(Literal::Nil));
                assert_incorrect_type_expr(expr, "nil");
            }

            #[test]
            fn negate_string_via_manual_construction() {
                let expr = unary(Minus, lit_string("x"));
                assert_incorrect_type_expr(expr, "string");
            }
        }

        mod error_messages {
            use super::*;

            #[test]
            fn addition_error_includes_expected_type() {
                let err = eval_parse("1 + true").unwrap_err();
                assert_eq!(
                    err.to_string(),
                    "Unexpected operand Number(1.0) for operator + at line 1!"
                );
            }

            #[test]
            fn subtraction_error_includes_expected_type() {
                let err = eval_parse("\"a\" - \"b\"").unwrap_err();
                assert_eq!(
                    err.to_string(),
                    "Incorrect operator `Token { token_type: Minus, lexeme: \"-\", line: 0 }`!"
                );
            }

            #[test]
            fn comparison_error_includes_expected_type() {
                let err = eval_parse("true < 1").unwrap_err();
                assert_eq!(
                    err.to_string(),
                    "Unexpected operand Boolean(true) for operator < at line 1!"
                );
            }

            #[test]
            fn unary_negation_error_includes_expected_type() {
                let err = eval_parse("-nil").unwrap_err();
                assert_eq!(
                    err.to_string(),
                    "Unexpected operand Nil for operator - at line 1!"
                );
            }

            #[test]
            fn mixed_addition_reports_right_operand_type() {
                let err = eval_parse("1 + true").unwrap_err();
                assert_eq!(
                    err.to_string(),
                    "Unexpected operand Number(1.0) for operator + at line 1!"
                );
            }

            #[test]
            fn invalid_left_operand_reported_first_for_subtraction() {
                let err = eval_parse("true - 1").unwrap_err();
                assert_eq!(
                    err.to_string(),
                    "Unexpected operand Boolean(true) for operator - at line 1!"
                );
            }
        }
    }

    mod edge_cases {
        use super::*;
        use crate::rlox::token::TokenType::EqualEqual;

        #[test]
        fn subtracting_larger_from_smaller() {
            assert_number(eval_ok("1 - 100"), -99.0);
        }

        #[test]
        fn multiplying_by_zero() {
            assert_number(eval_ok("0 * 999"), 0.0);
        }

        #[test]
        fn comparing_equal_floats() {
            assert_bool(eval_ok("1.0 >= 1.0"), true);
        }

        #[test]
        fn not_on_expression_result() {
            assert_bool(eval_ok("!(1 < 2)"), false);
        }

        #[test]
        fn grouping_around_unary() {
            assert_number(eval_ok("(-5)"), -5.0);
        }

        #[test]
        fn equality_short_circuits_before_type_check_on_manual_token() {
            let expr = binary(lit_number(1), EqualEqual, lit_string("1"));
            assert_bool(eval_expr_ok(expr), false);
        }

        #[test]
        fn string_concat_does_not_add_separators() {
            assert_str(eval_ok("\"1\" + \"2\""), "12");
        }

        #[test]
        fn float_equality_via_manual_token() {
            let expr = binary(lit_float(1.0), EqualEqual, lit_float(1.0));
            assert_bool(eval_expr_ok(expr), true);
        }

        #[test]
        fn integer_and_float_addition() {
            assert_number(eval_ok("1 + 2.5"), 3.5);
        }
    }

    mod identifiers {
        use super::*;
        use crate::rlox::eval::{RuntimeError, eval_statement};
        use crate::rlox::parser::tests::parse_statement_ok;

        fn eval_ok_with_env(env: &EnvRef, input: &str) -> Value {
            eval_expr(env, parse_ok(input))
                .unwrap_or_else(|e| panic!("eval failed for {input:?}: {e}"))
        }

        #[test]
        fn var_declaration_with_initializer() {
            let mut env = Env::new_global();
            let stmt = parse_statement_ok("var x = 42;");
            eval_statement(&mut env, stmt).unwrap();
            assert_number(eval_ok_with_env(&mut env, "x"), 42.0);
        }

        #[test]
        fn var_declaration_without_initializer_errors_on_read() {
            let env = Env::new_global();
            let stmt = parse_statement_ok("var x;");
            eval_statement(&env, stmt).unwrap();

            assert_eq!(Env::get(&env, "x"), Some(Value::Undefined));
            let result = eval_expr(&env, parse_ok("x"));
            assert!(matches!(
                result,
                Err(RuntimeError::IdentifierNotInitialized(_))
            ));
        }

        #[test]
        fn assignment_initializes_uninitialized_variable() {
            let env = Env::new_global();
            eval_statement(&env, parse_statement_ok("var x;")).unwrap();

            assert_number(eval_expr(&env, parse_ok("x = 42")).unwrap(), 42.0);
            assert_number(eval_expr(&env, parse_ok("x")).unwrap(), 42.0);
        }

        #[test]
        fn nil_initializer_counts_as_initialized() {
            let env = Env::new_global();
            eval_statement(&env, parse_statement_ok("var x = nil;")).unwrap();

            assert_nil(eval_expr(&env, parse_ok("x")).unwrap());
        }

        #[test]
        fn expression_statement_returns_value() {
            let env = Env::new_global();

            let value = eval_statement(&env, parse_statement_ok("1 + 2;")).unwrap();

            assert!(matches!(
                value,
                Normal(Some(Value::Number(number))) if number == 3.0
            ));
        }

        #[test]
        fn var_declaration_with_expression_initializer() {
            let mut env = Env::new_global();
            let stmt = parse_statement_ok("var x = 1 + 2 * 3;");
            eval_statement(&mut env, stmt).unwrap();
            assert_number(eval_ok_with_env(&mut env, "x"), 7.0);
        }

        #[test]
        fn var_declaration_with_string_initializer() {
            let mut env = Env::new_global();
            let stmt = parse_statement_ok("var name = \"hello\";");
            eval_statement(&mut env, stmt).unwrap();
            assert_str(eval_ok_with_env(&mut env, "name"), "hello");
        }

        #[test]
        fn identifier_lookup_after_declaration() {
            let mut env = Env::new_global();
            eval_statement(&mut env, parse_statement_ok("var a = 1;")).unwrap();
            eval_statement(&mut env, parse_statement_ok("var b = 2;")).unwrap();
            assert_number(eval_ok_with_env(&mut env, "a"), 1.0);
            assert_number(eval_ok_with_env(&mut env, "b"), 2.0);
        }

        #[test]
        fn identifier_used_in_expression() {
            let mut env = Env::new_global();
            eval_statement(&mut env, parse_statement_ok("var x = 10;")).unwrap();
            assert_number(eval_ok_with_env(&mut env, "x + 5"), 15.0);
            assert_number(eval_ok_with_env(&mut env, "x * 2"), 20.0);
            assert_number(eval_ok_with_env(&mut env, "x - 3"), 7.0);
            assert_number(eval_ok_with_env(&mut env, "x / 2"), 5.0);
        }

        #[test]
        fn identifier_used_in_comparison() {
            let mut env = Env::new_global();
            eval_statement(&mut env, parse_statement_ok("var x = 5;")).unwrap();
            assert_bool(eval_ok_with_env(&mut env, "x > 3"), true);
            assert_bool(eval_ok_with_env(&mut env, "x < 10"), true);
            assert_bool(eval_ok_with_env(&mut env, "x == 5"), true);
            assert_bool(eval_ok_with_env(&mut env, "x != 6"), true);
        }

        #[test]
        fn identifier_used_in_ternary() {
            let mut env = Env::new_global();
            eval_statement(&mut env, parse_statement_ok("var cond = true;")).unwrap();
            assert_number(eval_ok_with_env(&mut env, "cond ? 1 : 2"), 1.0);
            eval_statement(&mut env, parse_statement_ok("var cond = false;")).unwrap();
            assert_number(eval_ok_with_env(&mut env, "cond ? 1 : 2"), 2.0);
        }

        #[test]
        fn identifier_used_in_grouping() {
            let mut env = Env::new_global();
            eval_statement(&mut env, parse_statement_ok("var x = 3;")).unwrap();
            assert_number(eval_ok_with_env(&mut env, "(x)"), 3.0);
            assert_number(eval_ok_with_env(&mut env, "((x))"), 3.0);
        }

        #[test]
        fn multiple_variables_in_expression() {
            let mut env = Env::new_global();
            eval_statement(&mut env, parse_statement_ok("var a = 1;")).unwrap();
            eval_statement(&mut env, parse_statement_ok("var b = 2;")).unwrap();
            eval_statement(&mut env, parse_statement_ok("var c = 3;")).unwrap();
            assert_number(eval_ok_with_env(&mut env, "a + b + c"), 6.0);
            assert_number(eval_ok_with_env(&mut env, "a * b * c"), 6.0);
        }

        #[test]
        fn identifier_not_found_returns_error() {
            let mut env = Env::new_global();
            let err = eval_expr(&mut env, parse_ok("undefined_var")).unwrap_err();
            assert!(matches!(err, RuntimeError::IdentifierNotFound(_)));
        }

        #[test]
        fn identifier_not_found_error_message() {
            let mut env = Env::new_global();
            let err = eval_expr(&mut env, parse_ok("missing")).unwrap_err();
            assert_eq!(
                err.to_string(),
                "Identifier Token { token_type: Identifier, lexeme: \"missing\", line: 0 } not found!"
            );
        }

        #[test]
        fn redefine_variable() {
            let mut env = Env::new_global();
            eval_statement(&mut env, parse_statement_ok("var x = 1;")).unwrap();
            assert_number(eval_ok_with_env(&mut env, "x"), 1.0);
            eval_statement(&mut env, parse_statement_ok("var x = 2;")).unwrap();
            assert_number(eval_ok_with_env(&mut env, "x"), 2.0);
        }

        #[test]
        fn variable_shadowing_not_supported_in_same_scope() {
            // Current implementation allows redefinition in same scope
            let mut env = Env::new_global();
            eval_statement(&mut env, parse_statement_ok("var x = 1;")).unwrap();
            eval_statement(&mut env, parse_statement_ok("var x = 2;")).unwrap();
            assert_number(eval_ok_with_env(&mut env, "x"), 2.0);
        }

        mod assignment {
            use super::*;
            use crate::rlox::eval::eval_statement;
            use crate::rlox::parser::tests::parse_statement_ok;

            fn eval_ok_with_env(env: &EnvRef, input: &str) -> Value {
                eval_expr(env, parse_ok(input))
                    .unwrap_or_else(|e| panic!("eval failed for {input:?}: {e}"))
            }

            #[test]
            fn simple_assignment() {
                let mut env = Env::new_global();
                eval_statement(&mut env, parse_statement_ok("var x = 1;")).unwrap();
                assert_number(eval_ok_with_env(&mut env, "x = 42"), 42.0);
                assert_number(eval_ok_with_env(&mut env, "x"), 42.0);
            }

            #[test]
            fn assignment_with_expression_rhs() {
                let mut env = Env::new_global();
                eval_statement(&mut env, parse_statement_ok("var x = 1;")).unwrap();
                assert_number(eval_ok_with_env(&mut env, "x = 1 + 2 * 3"), 7.0);
                assert_number(eval_ok_with_env(&mut env, "x"), 7.0);
            }

            #[test]
            fn assignment_with_string() {
                let mut env = Env::new_global();
                eval_statement(&mut env, parse_statement_ok("var x = \"old\";")).unwrap();
                assert_str(eval_ok_with_env(&mut env, r#"x = "new""#), "new");
                assert_str(eval_ok_with_env(&mut env, "x"), "new");
            }

            #[test]
            fn assignment_with_nil() {
                let mut env = Env::new_global();
                eval_statement(&mut env, parse_statement_ok("var x = 1;")).unwrap();
                assert_nil(eval_ok_with_env(&mut env, "x = nil"));
                assert_nil(eval_ok_with_env(&mut env, "x"));
            }

            #[test]
            fn assignment_with_unary_rhs() {
                let mut env = Env::new_global();
                eval_statement(&mut env, parse_statement_ok("var x = 1;")).unwrap();
                assert_number(eval_ok_with_env(&mut env, "x = -5"), -5.0);
                assert_number(eval_ok_with_env(&mut env, "x"), -5.0);
            }

            #[test]
            fn chained_assignment() {
                let mut env = Env::new_global();
                eval_statement(&mut env, parse_statement_ok("var a = 1;")).unwrap();
                eval_statement(&mut env, parse_statement_ok("var b = 2;")).unwrap();
                assert_number(eval_ok_with_env(&mut env, "a = b = 3"), 3.0);
                assert_number(eval_ok_with_env(&mut env, "a"), 3.0);
                assert_number(eval_ok_with_env(&mut env, "b"), 3.0);
            }

            #[test]
            fn chained_assignment_right_associative() {
                let mut env = Env::new_global();
                eval_statement(&mut env, parse_statement_ok("var a = 1;")).unwrap();
                eval_statement(&mut env, parse_statement_ok("var b = 2;")).unwrap();
                eval_statement(&mut env, parse_statement_ok("var c = 3;")).unwrap();
                assert_number(eval_ok_with_env(&mut env, "a = b = c = 4"), 4.0);
                assert_number(eval_ok_with_env(&mut env, "a"), 4.0);
                assert_number(eval_ok_with_env(&mut env, "b"), 4.0);
                assert_number(eval_ok_with_env(&mut env, "c"), 4.0);
            }

            #[test]
            fn assignment_in_ternary_then_branch() {
                let mut env = Env::new_global();
                eval_statement(&mut env, parse_statement_ok("var x = 0;")).unwrap();
                eval_statement(&mut env, parse_statement_ok("var y = 0;")).unwrap();
                assert_number(eval_ok_with_env(&mut env, "true ? x = 1 : y = 2"), 1.0);
                assert_number(eval_ok_with_env(&mut env, "x"), 1.0);
                assert_number(eval_ok_with_env(&mut env, "y"), 0.0);
            }

            #[test]
            fn assignment_in_ternary_else_branch() {
                let mut env = Env::new_global();
                eval_statement(&mut env, parse_statement_ok("var x = 0;")).unwrap();
                eval_statement(&mut env, parse_statement_ok("var y = 0;")).unwrap();
                assert_number(eval_ok_with_env(&mut env, "false ? x = 1 : y = 2"), 2.0);
                assert_number(eval_ok_with_env(&mut env, "x"), 0.0);
                assert_number(eval_ok_with_env(&mut env, "y"), 2.0);
            }

            #[test]
            fn assignment_in_grouping() {
                let mut env = Env::new_global();
                eval_statement(&mut env, parse_statement_ok("var x = 0;")).unwrap();
                assert_number(eval_ok_with_env(&mut env, "(x = 5)"), 5.0);
                assert_number(eval_ok_with_env(&mut env, "x"), 5.0);
            }

            #[test]
            fn assignment_as_expression_statement() {
                let env = Env::new_global();
                eval_statement(&env, parse_statement_ok("var x = 0;")).unwrap();
                let stmt = parse_statement_ok("x = 42;");
                eval_statement(&env, stmt).unwrap();
                assert_number(eval_ok_with_env(&env, "x"), 42.0);
            }

            #[test]
            fn assignment_with_complex_rhs() {
                let mut env = Env::new_global();
                eval_statement(&mut env, parse_statement_ok("var x = 0;")).unwrap();
                assert_number(eval_ok_with_env(&mut env, "x = (1 + 2) * 3"), 9.0);
                assert_number(eval_ok_with_env(&mut env, "x"), 9.0);
            }

            #[test]
            fn assignment_returns_rhs_value() {
                let mut env = Env::new_global();
                eval_statement(&mut env, parse_statement_ok("var x = 0;")).unwrap();
                let result = eval_ok_with_env(&mut env, "x = 99");
                assert_number(result, 99.0);
            }

            #[test]
            fn assignment_with_ternary_rhs() {
                let mut env = Env::new_global();
                eval_statement(&mut env, parse_statement_ok("var x = 0;")).unwrap();
                eval_statement(&mut env, parse_statement_ok("var cond = true;")).unwrap();
                assert_number(eval_ok_with_env(&mut env, "x = cond ? 1 : 2"), 1.0);
                assert_number(eval_ok_with_env(&mut env, "x"), 1.0);
                eval_statement(&mut env, parse_statement_ok("var cond = false;")).unwrap();
                assert_number(eval_ok_with_env(&mut env, "x = cond ? 1 : 2"), 2.0);
                assert_number(eval_ok_with_env(&mut env, "x"), 2.0);
            }

            #[test]
            fn assignment_precedence_lower_than_ternary() {
                let mut env = Env::new_global();
                eval_statement(&mut env, parse_statement_ok("var a = 0;")).unwrap();
                assert_number(eval_ok_with_env(&mut env, "a = true ? 1 : 2"), 1.0);
                assert_number(eval_ok_with_env(&mut env, "a"), 1.0);
            }
        }

        mod nested_environment {
            use super::*;
            use crate::rlox::parser::tests::parse_one_expression;

            #[test]
            fn nested_env_child_can_read_parent() {
                let parent = Env::new_global();
                Env::define(&parent, "x".to_string(), Value::Number(10.0));
                let child = Env::from_env(&parent);

                assert_number(eval_expr(&child, parse_one_expression("x")).unwrap(), 10.0);
            }

            #[test]
            fn nested_env_child_can_shadow_parent() {
                let parent = Env::new_global();
                Env::define(&parent, "x".to_string(), Value::Number(10.0));
                let child = Env::from_env(&parent);
                Env::define(&child, "x".to_string(), Value::Number(20.0));

                assert_number(eval_expr(&child, parse_one_expression("x")).unwrap(), 20.0);
                assert_number(eval_expr(&parent, parse_one_expression("x")).unwrap(), 10.0);
            }

            #[test]
            fn nested_env_assignment_updates_parent() {
                let parent = Env::new_global();
                Env::define(&parent, "x".to_string(), Value::Number(10.0));
                let child = Env::from_env(&parent);

                assert_number(
                    eval_expr(&child, parse_one_expression("x = 20")).unwrap(),
                    20.0,
                );
                assert_number(eval_expr(&parent, parse_one_expression("x")).unwrap(), 20.0);
            }

            #[test]
            fn nested_env_assignment_to_undefined_name_returns_error() {
                let parent = Env::new_global();
                let child = Env::from_env(&parent);

                let result = eval_expr(&child, parse_one_expression("y = 30"));

                assert!(matches!(result, Err(RuntimeError::EvaluationError(_, _))));
                assert_eq!(Env::get(&child, "y"), None);
                assert_eq!(Env::get(&parent, "y"), None);
            }

            #[test]
            fn three_level_nested_env() {
                let grandparent = Env::new_global();
                Env::define(&grandparent, "a".to_string(), Value::Number(1.0));
                let parent = Env::from_env(&grandparent);
                Env::define(&parent, "b".to_string(), Value::Number(2.0));
                let child = Env::from_env(&parent);
                Env::define(&child, "c".to_string(), Value::Number(3.0));

                assert_number(eval_expr(&child, parse_one_expression("a")).unwrap(), 1.0);
                assert_number(eval_expr(&child, parse_one_expression("b")).unwrap(), 2.0);
                assert_number(eval_expr(&child, parse_one_expression("c")).unwrap(), 3.0);
            }

            #[test]
            fn nested_env_assignment_through_levels() {
                let grandparent = Env::new_global();
                Env::define(&grandparent, "x".to_string(), Value::Number(1.0));
                let parent = Env::from_env(&grandparent);
                let child = Env::from_env(&parent);

                assert_number(
                    eval_expr(&child, parse_one_expression("x = 100")).unwrap(),
                    100.0,
                );
                assert_number(
                    eval_expr(&grandparent, parse_one_expression("x")).unwrap(),
                    100.0,
                );
            }

            #[test]
            fn nested_env_assignment_updates_nearest_binding() {
                let grandparent = Env::new_global();
                Env::define(&grandparent, "x".to_string(), Value::Number(1.0));
                let parent = Env::from_env(&grandparent);
                Env::define(&parent, "x".to_string(), Value::Number(2.0));
                let child = Env::from_env(&parent);

                assert_number(
                    eval_expr(&child, parse_one_expression("x = 3")).unwrap(),
                    3.0,
                );
                assert_number(eval_expr(&parent, parse_one_expression("x")).unwrap(), 3.0);
                assert_number(
                    eval_expr(&grandparent, parse_one_expression("x")).unwrap(),
                    1.0,
                );
            }

            #[test]
            fn uninitialized_child_binding_shadows_initialized_parent() {
                let parent = Env::new_global();
                Env::define(&parent, "x".to_string(), Value::Number(1.0));
                let child = Env::from_env(&parent);
                Env::define(&child, "x".to_string(), Value::Undefined);

                let result = eval_expr(&child, parse_one_expression("x"));

                assert!(matches!(
                    result,
                    Err(RuntimeError::IdentifierNotInitialized(_))
                ));
                assert_number(eval_expr(&parent, parse_one_expression("x")).unwrap(), 1.0);
            }

            #[test]
            fn child_assignment_initializes_parent_binding() {
                let parent = Env::new_global();
                Env::define(&parent, "x".to_string(), Value::Undefined);
                let child = Env::from_env(&parent);

                assert_number(
                    eval_expr(&child, parse_one_expression("x = 2")).unwrap(),
                    2.0,
                );
                assert_number(eval_expr(&parent, parse_one_expression("x")).unwrap(), 2.0);
            }
        }

        mod block_environment {
            use super::*;

            #[test]
            fn block_local_does_not_escape() {
                let env = Env::new_global();
                let block = Statement::BlockStatement(Block {
                    statements: vec![parse_statement_ok("var local = 1;")],
                });

                eval_statement(&env, block).unwrap();

                assert_eq!(Env::get(&env, "local"), None);
            }

            #[test]
            fn block_can_read_parent_binding() {
                let env = Env::new_global();
                Env::define(&env, "outer".to_string(), Value::Number(1.0));
                let block = Statement::BlockStatement(Block {
                    statements: vec![parse_statement_ok("outer;")],
                });

                eval_statement(&env, block).unwrap();
            }

            #[test]
            fn assignment_in_block_updates_outer_binding() {
                let env = Env::new_global();
                Env::define(&env, "x".to_string(), Value::Number(1.0));
                let block = Statement::BlockStatement(Block {
                    statements: vec![parse_statement_ok("x = 2;")],
                });

                eval_statement(&env, block).unwrap();

                assert_eq!(Env::get(&env, "x"), Some(Value::Number(2.0)));
            }

            #[test]
            fn block_shadowing_preserves_outer_binding() {
                let env = Env::new_global();
                Env::define(&env, "x".to_string(), Value::Number(1.0));
                let block = Statement::BlockStatement(Block {
                    statements: vec![
                        parse_statement_ok("var x = 2;"),
                        parse_statement_ok("x = 3;"),
                    ],
                });

                eval_statement(&env, block).unwrap();

                assert_eq!(Env::get(&env, "x"), Some(Value::Number(1.0)));
            }

            #[test]
            fn nested_block_assignment_updates_nearest_binding() {
                let env = Env::new_global();
                Env::define(&env, "x".to_string(), Value::Number(1.0));
                Env::define(&env, "observed".to_string(), Value::Nil);
                let inner = Statement::BlockStatement(Block {
                    statements: vec![parse_statement_ok("x = 3;")],
                });
                let outer = Statement::BlockStatement(Block {
                    statements: vec![
                        parse_statement_ok("var x = 2;"),
                        inner,
                        parse_statement_ok("observed = x;"),
                    ],
                });

                eval_statement(&env, outer).unwrap();

                assert_eq!(Env::get(&env, "x"), Some(Value::Number(1.0)));
                assert_eq!(Env::get(&env, "observed"), Some(Value::Number(3.0)));
            }

            #[test]
            fn parsed_block_creates_nested_scope() {
                let env = Env::new_global();
                Env::define(&env, "x".to_string(), Value::Number(1.0));

                let result =
                    eval_statement(&env, parse_statement_ok("{ var x = 2; x = 3; }")).unwrap();
                assert!(matches!(result, Normal(None)));

                assert_eq!(Env::get(&env, "x"), Some(Value::Number(1.0)));
            }

            #[test]
            fn parsed_block_local_does_not_escape() {
                let env = Env::new_global();

                let result =
                    eval_statement(&env, parse_statement_ok("{ var local = 1; }")).unwrap();
                assert!(matches!(result, Normal(None)));

                assert_eq!(Env::get(&env, "local"), None);
            }

            #[test]
            fn parsed_block_assignment_updates_outer_binding() {
                let env = Env::new_global();
                Env::define(&env, "x".to_string(), Value::Number(1.0));

                let result = eval_statement(&env, parse_statement_ok("{ x = 2; }")).unwrap();
                assert!(matches!(result, Normal(None)));

                assert_eq!(Env::get(&env, "x"), Some(Value::Number(2.0)));
            }

            #[test]
            fn parsed_nested_block_assignment_updates_nearest_binding() {
                let env = Env::new_global();
                Env::define(&env, "x".to_string(), Value::Number(1.0));
                Env::define(&env, "observed".to_string(), Value::Nil);

                let result = eval_statement(
                    &env,
                    parse_statement_ok("{ var x = 2; { x = 3; } observed = x; }"),
                )
                .unwrap();
                assert!(matches!(result, Normal(None)));

                assert_eq!(Env::get(&env, "x"), Some(Value::Number(1.0)));
                assert_eq!(Env::get(&env, "observed"), Some(Value::Number(3.0)));
            }
        }
    }

    mod class_properties {
        use super::*;
        use crate::rlox::parser::tests::parse_statement_ok;

        fn property_name(name: &str) -> Token {
            Token::new(TokenType::Identifier, name.to_string(), 1)
        }

        fn declare_class(env: &EnvRef) {
            eval_statement(env, parse_statement_ok("class Box {}"))
                .unwrap_or_else(|error| panic!("class declaration failed: {error}"));
        }

        fn instantiate(env: &EnvRef, variable: &str) {
            eval_statement(env, parse_statement_ok(&format!("var {variable} = Box();")))
                .unwrap_or_else(|error| panic!("instance creation failed: {error}"));
        }

        fn get_property(env: &EnvRef, object: &str, name: &str) -> Result<Value, RuntimeError> {
            eval_expr(
                env,
                Expr::GetProperty {
                    object: Box::new(parse_ok(object)),
                    name: property_name(name),
                },
            )
        }

        fn set_property(
            env: &EnvRef,
            object: &str,
            name: &str,
            value: &str,
        ) -> Result<Value, RuntimeError> {
            eval_expr(
                env,
                Expr::SetProperty {
                    object: Box::new(parse_ok(object)),
                    name: property_name(name),
                    value: Box::new(parse_ok(value)),
                },
            )
        }

        #[test]
        fn class_declaration_binds_a_zero_arity_constructor() {
            let env = Env::new_global();
            declare_class(&env);

            let Some(ClassValue(class)) = Env::get(&env, "Box") else {
                panic!("expected Box to be class");
            };
            assert_eq!(class.get_name(), "Box");
            assert_eq!(class.get_arity(), 0);
        }

        #[test]
        fn constructing_a_class_produces_an_instance() {
            let env = Env::new_global();
            declare_class(&env);
            instantiate(&env, "box");

            assert!(matches!(
                Env::get(&env, "box"),
                Some(Value::ClassInstance(_))
            ));
        }

        #[test]
        fn assignment_returns_and_stores_the_assigned_value() {
            let env = Env::new_global();
            declare_class(&env);
            instantiate(&env, "box");

            assert_number(set_property(&env, "box", "value", "40 + 2").unwrap(), 42.0);
            assert_number(get_property(&env, "box", "value").unwrap(), 42.0);
        }

        #[test]
        fn assigning_an_existing_property_overwrites_it() {
            let env = Env::new_global();
            declare_class(&env);
            instantiate(&env, "box");

            set_property(&env, "box", "value", "1").unwrap();
            set_property(&env, "box", "value", "2").unwrap();

            assert_number(get_property(&env, "box", "value").unwrap(), 2.0);
        }

        #[test]
        fn properties_accept_each_lox_value_kind() {
            let env = Env::new_global();
            declare_class(&env);
            instantiate(&env, "box");

            set_property(&env, "box", "text", r#""lox""#).unwrap();
            set_property(&env, "box", "flag", "true").unwrap();
            set_property(&env, "box", "nothing", "nil").unwrap();

            assert_str(get_property(&env, "box", "text").unwrap(), "lox");
            assert_bool(get_property(&env, "box", "flag").unwrap(), true);
            assert_nil(get_property(&env, "box", "nothing").unwrap());
        }

        #[test]
        fn aliases_mutate_the_same_instance() {
            let env = Env::new_global();
            declare_class(&env);
            instantiate(&env, "original");
            eval_statement(&env, parse_statement_ok("var alias = original;")).unwrap();

            set_property(&env, "alias", "value", "42").unwrap();

            assert_number(get_property(&env, "original", "value").unwrap(), 42.0);
        }

        #[test]
        fn separate_instances_own_separate_property_maps() {
            let env = Env::new_global();
            declare_class(&env);
            instantiate(&env, "first");
            instantiate(&env, "second");

            set_property(&env, "first", "value", "1").unwrap();
            assert!(matches!(
                get_property(&env, "second", "value"),
                Err(RuntimeError::EvaluationError(_, _))
            ));

            set_property(&env, "second", "value", "2").unwrap();
            assert_number(get_property(&env, "first", "value").unwrap(), 1.0);
            assert_number(get_property(&env, "second", "value").unwrap(), 2.0);
        }

        #[test]
        fn reading_an_unknown_property_is_a_runtime_error() {
            let env = Env::new_global();
            declare_class(&env);
            instantiate(&env, "box");

            let Err(RuntimeError::EvaluationError(message, token)) =
                get_property(&env, "box", "missing")
            else {
                panic!("expected missing property error");
            };
            assert!(message.contains("Property not found"));
            assert!(message.contains("Box"));
            assert_eq!(token.lexeme, "missing");
        }

        #[test]
        fn reading_a_property_from_a_non_instance_is_a_runtime_error() {
            let error = get_property(&Env::new_global(), "42", "value").unwrap_err();

            assert!(matches!(
                error,
                RuntimeError::EvaluationError(message, token)
                    if message.contains("Cannot get property") && token.lexeme == "value"
            ));
        }

        #[test]
        fn assigning_a_property_on_a_non_instance_does_not_evaluate_the_value() {
            let error = set_property(&Env::new_global(), "42", "value", "missing").unwrap_err();

            assert!(matches!(
                error,
                RuntimeError::EvaluationError(message, _)
                    if message.contains("Cannot get property")
            ));
        }

        #[test]
        fn constructor_arguments_are_rejected() {
            let env = Env::new_global();
            declare_class(&env);

            let Err(RuntimeError::EvaluationError(message, _)) =
                eval_expr(&env, parse_ok("Box(1)"))
            else {
                panic!("expected constructor arity error");
            };
            assert!(message.contains("Expected 0 arguments but got 1"));
        }

        #[test]
        fn an_instance_compares_equal_to_its_alias() {
            let env = Env::new_global();
            declare_class(&env);
            instantiate(&env, "original");
            eval_statement(&env, parse_statement_ok("var alias = original;")).unwrap();

            assert_bool(
                eval_expr(&env, parse_ok("original == alias")).unwrap(),
                true,
            );
        }

        #[test]
        fn separately_constructed_instances_are_not_equal() {
            let env = Env::new_global();
            declare_class(&env);
            instantiate(&env, "first");
            instantiate(&env, "second");

            assert_bool(eval_expr(&env, parse_ok("first == second")).unwrap(), false);
        }
    }

    mod class_constructors {
        use super::*;
        use crate::rlox::parser::tests::parse_statement_ok;

        fn evaluate(env: &EnvRef, source: &str) -> ExecFlow {
            eval_statement(env, parse_statement_ok(source))
                .unwrap_or_else(|error| panic!("evaluation failed for {source:?}: {error}"))
        }

        #[test]
        fn class_arity_matches_its_constructor_parameters() {
            let env = Env::new_global();
            evaluate(&env, "class Pair { init(left, right) {} }");

            let Some(ClassValue(class)) = Env::get(&env, "Pair") else {
                panic!("expected Pair to be class");
            };
            assert_eq!(class.get_arity(), 2);
        }

        #[test]
        fn zero_arity_constructor_runs_when_an_instance_is_created() {
            let env = Env::new_global();
            evaluate(&env, "class Box { init() { this.value = 42; } }");
            evaluate(&env, "var box = Box();");

            assert_number(eval_expr(&env, parse_ok("box.value")).unwrap(), 42.0);
        }

        #[test]
        fn constructor_receives_arguments_and_initializes_the_instance() {
            let env = Env::new_global();
            evaluate(
                &env,
                "class Pair {
                    init(left, right) {
                        this.left = left;
                        this.right = right;
                    }
                 }",
            );
            evaluate(&env, "var pair = Pair(20, 22);");

            assert_number(
                eval_expr(&env, parse_ok("pair.left + pair.right")).unwrap(),
                42.0,
            );
        }

        #[test]
        fn constructor_call_returns_the_new_instance_after_a_bare_return() {
            let env = Env::new_global();
            evaluate(
                &env,
                "class Box {
                    init() {
                        this.value = 42;
                        return;
                        this.value = 0;
                    }
                 }",
            );
            evaluate(&env, "var box = Box();");

            assert!(matches!(
                Env::get(&env, "box"),
                Some(Value::ClassInstance(_))
            ));
            assert_number(eval_expr(&env, parse_ok("box.value")).unwrap(), 42.0);
        }

        #[test]
        fn directly_called_initializer_implicitly_returns_its_receiver() {
            let env = Env::new_global();
            evaluate(&env, "class Box { init() {} }");
            evaluate(&env, "var box = Box();");

            let receiver = Env::get(&env, "box").expect("expected box instance");
            let result = eval_expr(&env, parse_ok("box.init()")).unwrap();
            assert!(result == receiver, "initializer should return its receiver");
        }

        #[test]
        fn directly_called_initializer_with_bare_return_returns_its_receiver() {
            let env = Env::new_global();
            evaluate(&env, "class Box { init() { return; } }");
            evaluate(&env, "var box = Box();");

            let receiver = Env::get(&env, "box").expect("expected box instance");
            let result = eval_expr(&env, parse_ok("box.init()")).unwrap();
            assert!(result == receiver, "initializer should return its receiver");
        }
    }

    mod class_methods {
        use super::*;
        use crate::rlox::interpreter::RloxError;
        use crate::rlox::parser::Parser;
        use crate::rlox::scanner::Scanner;

        fn evaluate_script(env: &EnvRef, source: &str) -> Result<Vec<ExecFlow>, RuntimeError> {
            let mut parser = Parser::new(Scanner::new(source.lines()));
            let mut results = Vec::new();

            loop {
                match parser.parse_statements() {
                    Ok(statement) => results.push(eval_statement(env, statement)?),
                    Err(RloxError::EOF) => return Ok(results),
                    Err(error) => panic!("parse failed for {source:?}: {error}"),
                }
            }
        }

        fn declare(env: &EnvRef, source: &str) {
            evaluate_script(env, source)
                .unwrap_or_else(|error| panic!("evaluation failed for {source:?}: {error}"));
        }

        fn eval_in(env: &EnvRef, source: &str) -> Result<Value, RuntimeError> {
            eval_expr(env, parse_ok(source))
        }

        #[test]
        fn method_lookup_returns_a_callable_with_name_and_arity() {
            let env = Env::new_global();
            declare(
                &env,
                "class Calculator { add(left, right) { return left + right; } }
                 var calculator = Calculator();",
            );

            let CallableValue(method) = eval_in(&env, "calculator.add").unwrap() else {
                panic!("expected calculator.add to be callable");
            };
            assert_eq!(method.get_name(), "add");
            assert_eq!(method.get_arity(), 2);
        }

        #[test]
        fn method_can_be_called_directly() {
            let env = Env::new_global();
            declare(
                &env,
                "class Calculator { add(left, right) { return left + right; } }
                 var calculator = Calculator();",
            );

            assert_number(eval_in(&env, "calculator.add(20, 22)").unwrap(), 42.0);
        }

        #[test]
        fn method_without_explicit_return_returns_nil() {
            let env = Env::new_global();
            declare(
                &env,
                "class Noop { run() { 42; } }
                 var noop = Noop();",
            );

            assert_nil(eval_in(&env, "noop.run()").unwrap());
        }

        #[test]
        fn method_can_read_a_binding_captured_when_the_class_is_declared() {
            let env = Env::new_global();
            declare(
                &env,
                "var offset = 2;
                 class Calculator { add_offset(value) { return value + offset; } }
                 var calculator = Calculator();",
            );

            assert_number(eval_in(&env, "calculator.add_offset(40)").unwrap(), 42.0);
        }

        #[test]
        fn method_can_be_stored_and_used_as_a_callback() {
            let env = Env::new_global();
            declare(
                &env,
                "class Calculator { double(value) { return value * 2; } }
                 var calculator = Calculator();
                 var callback = calculator.double;",
            );

            assert_number(eval_in(&env, "callback(21)").unwrap(), 42.0);
        }

        #[test]
        fn method_can_be_passed_directly_to_a_higher_order_function() {
            let env = Env::new_global();
            declare(
                &env,
                "fun invoke(callback, value) { return callback(value); }
                 class Calculator { double(value) { return value * 2; } }
                 var calculator = Calculator();",
            );

            assert_number(
                eval_in(&env, "invoke(calculator.double, 21)").unwrap(),
                42.0,
            );
        }

        #[test]
        fn instance_field_shadows_a_method_with_the_same_name() {
            let env = Env::new_global();
            declare(
                &env,
                "class Box { value() { return 1; } }
                 var box = Box();
                 box.value = 42;",
            );

            assert_number(eval_in(&env, "box.value").unwrap(), 42.0);
            let error = eval_in(&env, "box.value()").unwrap_err();
            assert!(matches!(
                error,
                RuntimeError::EvaluationError(message, _) if message.contains("is not callable")
            ));
        }

        #[test]
        fn too_few_method_arguments_is_an_error() {
            let env = Env::new_global();
            declare(
                &env,
                "class Calculator { add(left, right) { return left + right; } }
                 var calculator = Calculator();",
            );

            let Err(RuntimeError::EvaluationError(message, token)) =
                eval_in(&env, "calculator.add(1)")
            else {
                panic!("expected method arity error");
            };
            assert!(message.contains("Expected 2 arguments but got 1"));
            assert_eq!(token.token_type, TokenType::RightParen);
        }

        #[test]
        fn too_many_method_arguments_is_an_error() {
            let env = Env::new_global();
            declare(
                &env,
                "class Calculator { zero() { return 0; } }
                 var calculator = Calculator();",
            );

            let Err(RuntimeError::EvaluationError(message, _)) =
                eval_in(&env, "calculator.zero(1)")
            else {
                panic!("expected method arity error");
            };
            assert!(message.contains("Expected 0 arguments but got 1"));
        }

        #[test]
        fn method_runtime_error_is_propagated() {
            let env = Env::new_global();
            declare(
                &env,
                "class Broken { run() { return missing; } }
                 var broken = Broken();",
            );

            assert!(matches!(
                eval_in(&env, "broken.run()"),
                Err(RuntimeError::IdentifierNotFound(token)) if token.lexeme == "missing"
            ));
        }

        #[test]
        // #[ignore = "`this` receiver expressions and method binding are not implemented"]
        fn method_binds_this_to_the_receiver() {
            let env = Env::new_global();
            declare(
                &env,
                "class Box {
                    get_value() { return this.value; }
                 }
                 var box = Box();
                 box.value = 42;",
            );

            assert_number(eval_in(&env, "box.get_value()").unwrap(), 42.0);
        }

        #[test]
        // #[ignore = "`this` receiver expressions and method binding are not implemented"]
        fn extracted_method_remains_bound_to_its_original_receiver() {
            let env = Env::new_global();
            declare(
                &env,
                "class Box {
                    get_value() { return this.value; }
                 }
                 var box = Box();
                 box.value = 42;
                 var callback = box.get_value;",
            );

            assert_number(eval_in(&env, "callback()").unwrap(), 42.0);
        }

        #[test]
        // #[ignore = "`this` receiver expressions and method binding are not implemented"]
        fn callbacks_from_different_instances_keep_distinct_receivers() {
            let env = Env::new_global();
            declare(
                &env,
                "class Box {
                    get_value() { return this.value; }
                 }
                 var first = Box();
                 first.value = 1;
                 var second = Box();
                 second.value = 2;
                 var first_callback = first.get_value;
                 var second_callback = second.get_value;",
            );

            assert_number(eval_in(&env, "first_callback()").unwrap(), 1.0);
            assert_number(eval_in(&env, "second_callback()").unwrap(), 2.0);
        }

        #[test]
        // #[ignore = "`this` receiver expressions and method binding are not implemented"]
        fn nested_callback_created_by_method_captures_this() {
            let env = Env::new_global();
            declare(
                &env,
                "class Box {
                    callback() { return fun () { return this.value; }; }
                 }
                 var box = Box();
                 box.value = 42;
                 var callback = box.callback();",
            );

            assert_number(eval_in(&env, "callback()").unwrap(), 42.0);
        }

        #[test]
        // #[ignore = "`this` is not yet parsed or rejected by the resolver"]
        fn this_outside_a_method_is_rejected() {
            let mut parser = Parser::new(Scanner::new("print this;".lines()));
            let mut statement = parser
                .parse_statements()
                .unwrap_or_else(|error| panic!("`this` should parse before resolution: {error}"));

            let error = crate::rlox::var_resolver::Resolver::new()
                .resolve_statement(&mut statement)
                .expect_err("`this` outside a method should fail resolution");
            assert!(matches!(
                error,
                RloxError::ResolverError(token) if token.lexeme == "this"
            ));
        }
    }

    mod class_inheritance {
        use super::*;
        use crate::rlox::interpreter::RloxError;
        use crate::rlox::parser::Parser;
        use crate::rlox::scanner::Scanner;
        use crate::rlox::var_resolver::Resolver;

        fn evaluate_script(env: &EnvRef, source: &str) -> Result<(), RuntimeError> {
            let mut parser = Parser::new(Scanner::new(source.lines()));

            loop {
                match parser.parse_statements() {
                    Ok(statement) => {
                        eval_statement(env, statement)?;
                    }
                    Err(RloxError::EOF) => return Ok(()),
                    Err(error) => panic!("parse failed for {source:?}: {error}"),
                }
            }
        }

        fn evaluate_resolved_script(env: &EnvRef, source: &str) -> Result<(), RuntimeError> {
            let mut parser = Parser::new(Scanner::new(source.lines()));
            let mut resolver = Resolver::new();

            loop {
                match parser.parse_statements() {
                    Ok(mut statement) => {
                        resolver
                            .resolve_statement(&mut statement)
                            .unwrap_or_else(|error| {
                                panic!("resolution failed for {source:?}: {error}")
                            });
                        eval_statement(env, statement)?;
                    }
                    Err(RloxError::EOF) => return Ok(()),
                    Err(error) => panic!("parse failed for {source:?}: {error}"),
                }
            }
        }

        fn eval_in(env: &EnvRef, source: &str) -> Result<Value, RuntimeError> {
            eval_expr(env, parse_ok(source))
        }

        fn resolve_one(source: &str) -> Result<(), RloxError> {
            let mut parser = Parser::new(Scanner::new(source.lines()));
            let mut statement = parser.parse_statements()?;
            Resolver::new().resolve_statement(&mut statement)
        }

        #[test]
        fn subclass_inherits_a_method() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                r#"
                class Doughnut {
                    cook() {
                        return "Fry until golden brown.";
                    }
                }
                class BostonCream < Doughnut {}
                var doughnut = BostonCream();
                "#,
            )
            .unwrap();

            assert_str(
                eval_in(&env, "doughnut.cook()").unwrap(),
                "Fry until golden brown.",
            );
        }

        #[test]
        fn inherited_method_lookup_walks_multiple_superclasses() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                r#"
                class A {
                    method() { return "A"; }
                }
                class B < A {}
                class C < B {}
                var instance = C();
                "#,
            )
            .unwrap();

            assert_str(eval_in(&env, "instance.method()").unwrap(), "A");
        }

        #[test]
        fn subclass_method_overrides_inherited_method() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                r#"
                class A {
                    method() { return "A"; }
                }
                class B < A {
                    method() { return "B"; }
                }
                var instance = B();
                "#,
            )
            .unwrap();

            assert_str(eval_in(&env, "instance.method()").unwrap(), "B");
        }

        #[test]
        fn inherited_method_binds_this_to_subclass_instance() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                r#"
                class A {
                    value() { return this.number; }
                }
                class B < A {}
                var instance = B();
                instance.number = 42;
                "#,
            )
            .unwrap();

            assert_number(eval_in(&env, "instance.value()").unwrap(), 42.0);
        }

        #[test]
        fn superclass_must_be_a_class() {
            let env = Env::new_global();
            let error = evaluate_script(
                &env,
                r#"
                var NotAClass = "not a class";
                class Subclass < NotAClass {}
                "#,
            )
            .unwrap_err();

            assert!(matches!(
                error,
                RuntimeError::EvaluationError(message, token)
                    if message.contains("Super class must be a class")
                        && token.lexeme == "NotAClass"
            ));
        }

        #[test]
        fn undefined_superclass_is_an_error() {
            let error =
                evaluate_script(&Env::new_global(), "class Subclass < Missing {}").unwrap_err();

            assert!(matches!(
                error,
                RuntimeError::IdentifierNotFound(token) if token.lexeme == "Missing"
            ));
        }

        #[test]
        fn missing_inherited_method_is_an_error() {
            let env = Env::new_global();
            evaluate_script(&env, "class A {} class B < A {} var instance = B();").unwrap();

            assert!(matches!(
                eval_in(&env, "instance.missing"),
                Err(RuntimeError::EvaluationError(message, token))
                    if message.contains("Property not found") && token.lexeme == "missing"
            ));
        }

        #[test]
        fn class_cannot_inherit_from_itself() {
            let error = resolve_one("class Oops < Oops {}").unwrap_err();

            assert!(matches!(
                error,
                RloxError::ResolverError(token) if token.lexeme == "Oops"
            ));
        }

        #[test]
        #[ignore = "known issue: subclasses do not inherit initializer arity or execution"]
        fn subclass_inherits_initializer() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                r#"
                class Base {
                    init(value) {
                        this.value = value;
                    }
                }
                class Derived < Base {}
                var instance = Derived(42);
                "#,
            )
            .unwrap();

            assert_number(eval_in(&env, "instance.value").unwrap(), 42.0);
        }

        #[test]
        // #[ignore = "`super` expressions are not implemented yet"]
        fn super_calls_the_overridden_superclass_method() {
            let env = Env::new_global();
            evaluate_resolved_script(
                &env,
                r#"
                class A {
                    method() { return "A method"; }
                }
                class B < A {
                    method() { return "B method"; }
                    test() { return super.method(); }
                }
                class C < B {}
                var result = C().test();
                "#,
            )
            .unwrap();

            assert_eq!(
                Env::get(&env, "result"),
                Some(Value::Str("A method".to_string()))
            );
        }

        #[test]
        // #[ignore = "`super` expressions are not implemented yet"]
        fn super_method_is_bound_to_the_current_receiver() {
            let env = Env::new_global();
            evaluate_resolved_script(
                &env,
                r#"
                class A {
                    method() { return this.value; }
                }
                class B < A {
                    method() { return super.method(); }
                }
                var instance = B();
                instance.value = 42;
                var result = instance.method();
                "#,
            )
            .unwrap();

            assert_eq!(Env::get(&env, "result"), Some(Value::Number(42.0)));
        }

        #[test]
        // #[ignore = "`super` expressions are not implemented yet"]
        fn missing_super_method_is_a_runtime_error() {
            let error = evaluate_resolved_script(
                &Env::new_global(),
                r#"
                class A {}
                class B < A {
                    method() { return super.missing(); }
                }
                B().method();
                "#,
            )
            .unwrap_err();
            assert!(matches!(
                error,
                RuntimeError::EvaluationError(message, token)
                    if message.contains("property not found") && token.lexeme == "missing"
            ));
        }

        #[test]
        // #[ignore = "`super` expressions are not implemented yet"]
        fn super_outside_a_class_is_rejected() {
            let error = resolve_one("super.method();").unwrap_err();

            assert!(matches!(
                error,
                RloxError::ResolverError(token) if token.lexeme == "method"
            ));
        }

        #[test]
        // #[ignore = "`super` expressions are not implemented yet"]
        fn super_in_a_class_without_a_superclass_is_rejected() {
            let error = resolve_one("class A { method() { return super.method(); } }").unwrap_err();
            assert!(matches!(
                error,
                RloxError::ResolverError(token) if token.lexeme == "method"
            ));
        }
    }

    mod class_challenge_static_methods {
        use super::*;
        use crate::rlox::interpreter::RloxError;
        use crate::rlox::parser::Parser;
        use crate::rlox::scanner::Scanner;

        fn evaluate_script(env: &EnvRef, source: &str) -> Result<(), RuntimeError> {
            let mut parser = Parser::new(Scanner::new(source.lines()));

            loop {
                match parser.parse_statements() {
                    Ok(statement) => {
                        eval_statement(env, statement)?;
                    }
                    Err(RloxError::EOF) => return Ok(()),
                    Err(error) => panic!("parse failed for {source:?}: {error}"),
                }
            }
        }

        fn eval_in(env: &EnvRef, source: &str) -> Result<Value, RuntimeError> {
            eval_expr(env, parse_ok(source))
        }

        #[test]
        fn static_method_is_called_on_the_class() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                "class Math {
                    class square(n) {
                        return n * n;
                    }
                 }",
            )
            .unwrap();

            assert_number(eval_in(&env, "Math.square(3)").unwrap(), 9.0);
        }

        #[test]
        fn static_method_can_capture_its_declaration_environment() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                "var scale = 2;
                 class Math {
                    class scale(n) {
                        return n * scale;
                    }
                 }",
            )
            .unwrap();

            assert_number(eval_in(&env, "Math.scale(21)").unwrap(), 42.0);
        }

        #[test]
        fn extracted_static_method_remains_callable() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                "class Math {
                    class square(n) {
                        return n * n;
                    }
                 }
                var square = Math.square;",
            )
            .unwrap();

            assert_number(eval_in(&env, "square(4)").unwrap(), 16.0);
        }

        #[test]
        fn static_method_is_not_available_on_an_instance() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                "class Math {
                    class square(n) {
                        return n * n;
                    }
                 }
                 var math = Math();",
            )
            .unwrap();

            assert!(
                eval_in(&env, "math.square(3)").is_err(),
                "static methods must not be inherited by instances"
            );
        }

        #[test]
        fn static_method_rejects_the_wrong_number_of_arguments() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                "class Math {
                    class square(n) {
                        return n * n;
                    }
                 }",
            )
            .unwrap();

            let Err(RuntimeError::EvaluationError(message, _)) = eval_in(&env, "Math.square()")
            else {
                panic!("expected a static method arity error");
            };
            assert!(message.contains("Expected 1 arguments but got 0"));
        }
    }

    mod class_challenge_getters_and_setters {
        use super::*;
        use crate::rlox::interpreter::RloxError;
        use crate::rlox::parser::Parser;
        use crate::rlox::scanner::Scanner;

        fn evaluate_script(env: &EnvRef, source: &str) -> Result<(), RuntimeError> {
            let mut parser = Parser::new(Scanner::new(source.lines()));

            loop {
                match parser.parse_statements() {
                    Ok(statement) => {
                        eval_statement(env, statement)?;
                    }
                    Err(RloxError::EOF) => return Ok(()),
                    Err(error) => panic!("parse failed for {source:?}: {error}"),
                }
            }
        }

        fn eval_in(env: &EnvRef, source: &str) -> Result<Value, RuntimeError> {
            eval_expr(env, parse_ok(source))
        }

        #[test]
        fn getter_runs_when_its_property_is_read() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                "class Circle {
                    init(radius) {
                        this.radius = radius;
                    }

                    area {
                        return 3.141592653 * this.radius * this.radius;
                    }
                 }
                 var circle = Circle(4);",
            )
            .unwrap();

            let Value::Number(area) = eval_in(&env, "circle.area").unwrap() else {
                panic!("expected the area getter to return a number");
            };
            assert!((area - 50.265482448).abs() < 0.000000001);
        }

        #[test]
        fn getter_is_evaluated_again_on_each_read() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                "class Counter {
                    init() {
                        this.count = 0;
                    }

                    next {
                        this.count = this.count + 1;
                        return this.count;
                    }
                 }
                 var counter = Counter();
                 var first = counter.next;
                 var second = counter.next;",
            )
            .unwrap();

            assert_number(eval_in(&env, "first").unwrap(), 1.0);
            assert_number(eval_in(&env, "second").unwrap(), 2.0);
        }

        #[test]
        fn getter_result_can_participate_in_a_property_chain() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                "class Wrapper {
                    init(value) {
                        this.value = value;
                    }

                    wrapped {
                        return this.value;
                    }
                 }
                 class Box {}
                 var box = Box();
                 box.answer = 42;
                 var wrapper = Wrapper(box);",
            )
            .unwrap();

            assert_number(eval_in(&env, "wrapper.wrapped.answer").unwrap(), 42.0);
        }

        #[test]
        fn assignment_uses_the_existing_field_setter_and_shadows_a_getter() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                "class Box {
                    value {
                        return 1;
                    }
                 }
                 var box = Box();
                 box.value = 42;",
            )
            .unwrap();

            assert_number(eval_in(&env, "box.value").unwrap(), 42.0);
        }

        #[test]
        fn getter_is_not_a_method_that_can_be_called_with_parentheses() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                "class Box {
                    value {
                        return 42;
                    }
                 }
                 var box = Box();",
            )
            .unwrap();

            let Err(RuntimeError::EvaluationError(message, _)) = eval_in(&env, "box.value()")
            else {
                panic!("expected calling a getter result to fail");
            };
            assert!(message.contains("is not callable"));
        }

        #[test]
        fn runtime_error_inside_a_getter_is_propagated() {
            let env = Env::new_global();
            evaluate_script(
                &env,
                "class Broken {
                    value {
                        return missing;
                    }
                 }
                 var broken = Broken();",
            )
            .unwrap();

            assert!(matches!(
                eval_in(&env, "broken.value"),
                Err(RuntimeError::IdentifierNotFound(token)) if token.lexeme == "missing"
            ));
        }
    }

    mod functions {
        use super::*;
        use crate::rlox::interpreter::RloxError;
        use crate::rlox::parser::Parser;
        use crate::rlox::scanner::Scanner;

        fn evaluate_script(env: &EnvRef, source: &str) -> Result<Vec<ExecFlow>, RuntimeError> {
            let mut parser = Parser::new(Scanner::new(source.lines()));
            let mut results = Vec::new();

            loop {
                match parser.parse_statements() {
                    Ok(statement) => results.push(eval_statement(env, statement)?),
                    Err(RloxError::EOF) => return Ok(results),
                    Err(error) => panic!("parse failed for {source:?}: {error}"),
                }
            }
        }

        fn declare(env: &EnvRef, source: &str) {
            evaluate_script(env, source)
                .unwrap_or_else(|error| panic!("evaluation failed for {source:?}: {error}"));
        }

        fn eval_in(env: &EnvRef, source: &str) -> Result<Value, RuntimeError> {
            eval_expr(env, parse_ok(source))
        }

        fn number_in(env: &EnvRef, source: &str) -> f64 {
            let value = eval_in(env, source)
                .unwrap_or_else(|error| panic!("evaluation failed for {source:?}: {error}"));
            let Value::Number(number) = value else {
                panic!("expected number for {source:?}, got {value:?}");
            };
            number
        }

        mod declarations_and_calls {
            use super::*;

            #[test]
            fn declaration_binds_named_callable_with_arity() {
                let env = Env::new_global();
                declare(&env, "fun add(left, right) { return left + right; }");

                let Some(CallableValue(function)) = Env::get(&env, "add") else {
                    panic!("expected add to be bound to a callable");
                };
                assert_eq!(function.get_name(), "add");
                assert_eq!(function.get_arity(), 2);
                assert_eq!(CallableValue(function).to_string(), "<fn add>");
            }

            #[test]
            fn parameters_are_bound_to_arguments() {
                let env = Env::new_global();
                declare(&env, "fun add(left, right) { return left + right; }");

                assert_eq!(number_in(&env, "add(20, 22)"), 42.0);
            }

            #[test]
            fn supports_number_string_boolean_and_nil_returns() {
                let env = Env::new_global();
                declare(
                    &env,
                    r#"
                    fun number_value(unused) { return 42; }
                    fun string_value(unused) { return "lox"; }
                    fun boolean_value(unused) { return true; }
                    fun nil_value(unused) { return nil; }
                    "#,
                );

                assert_number(eval_in(&env, "number_value(nil)").unwrap(), 42.0);
                assert_str(eval_in(&env, "string_value(nil)").unwrap(), "lox");
                assert_bool(eval_in(&env, "boolean_value(nil)").unwrap(), true);
                assert_nil(eval_in(&env, "nil_value(nil)").unwrap());
            }

            #[test]
            fn empty_body_returns_nil() {
                let env = Env::new_global();
                declare(&env, "fun noop() {}");

                assert_nil(eval_in(&env, "noop()").unwrap());
            }

            #[test]
            fn declaration_evaluates_to_no_value() {
                let env = Env::new_global();
                let results = evaluate_script(&env, "fun noop() { 1; }").unwrap();

                assert!(matches!(results.as_slice(), [Normal(None)]));
            }

            #[test]
            fn call_without_return_is_a_nil_expression() {
                let env = Env::new_global();
                let results = evaluate_script(&env, "fun noop() { 1; 2; }\nnoop();").unwrap();

                assert!(matches!(
                    results.as_slice(),
                    [Normal(None), Normal(Some(Value::Nil))]
                ));
            }

            #[test]
            fn last_while_is_not_an_implicit_return() {
                let env = Env::new_global();
                declare(
                    &env,
                    "fun count() {
                        var i = 0;
                        while (i < 3) i = i + 1;
                    }",
                );

                assert_nil(eval_in(&env, "count()").unwrap());
            }

            #[test]
            fn last_block_is_not_an_implicit_return() {
                let env = Env::new_global();
                declare(&env, "fun numbers() { { 1; 2; } }");

                assert_nil(eval_in(&env, "numbers()").unwrap());
            }

            #[test]
            fn bare_return_returns_nil() {
                let env = Env::new_global();
                declare(&env, "fun noop() { return; }");

                assert_nil(eval_in(&env, "noop()").unwrap());
            }

            #[test]
            fn explicit_return_skips_remaining_body_statements() {
                let env = Env::new_global();
                declare(
                    &env,
                    "var touched = false;
                     fun stop(value) { return value; touched = true; }",
                );

                assert_eq!(number_in(&env, "stop(42)"), 42.0);
                assert_bool(eval_in(&env, "touched").unwrap(), false);
            }

            #[test]
            fn return_propagates_through_if_and_nested_block() {
                let env = Env::new_global();
                declare(
                    &env,
                    "fun choose(condition) {
                        if (condition) { { return 1; } }
                        return 2;
                    }",
                );

                assert_eq!(number_in(&env, "choose(true)"), 1.0);
                assert_eq!(number_in(&env, "choose(false)"), 2.0);
            }

            #[test]
            fn arguments_are_evaluated_left_to_right() {
                let env = Env::new_global();
                declare(
                    &env,
                    "var counter = 0;
                     fun pair(left, right) { return left * 10 + right; }",
                );

                assert_eq!(
                    number_in(&env, "pair(counter = counter + 1, counter = counter + 1)"),
                    12.0
                );
                assert_eq!(number_in(&env, "counter"), 2.0);
            }

            #[test]
            fn function_value_can_be_aliased_and_called() {
                let env = Env::new_global();
                declare(
                    &env,
                    "fun identity(value) { return value; }
                     var alias = identity;",
                );

                assert_eq!(number_in(&env, "alias(42)"), 42.0);
            }

            #[test]
            fn closure_captures_and_mutates_enclosing_binding() {
                let env = Env::new_global();
                declare(
                    &env,
                    "fun make_counter(seed) {
                        fun increment(amount) {
                            seed = seed + amount;
                            return seed;
                        }
                        return increment;
                     }
                     var counter = make_counter(10);",
                );

                assert_eq!(number_in(&env, "counter(2)"), 12.0);
                assert_eq!(number_in(&env, "counter(3)"), 15.0);
            }

            #[test]
            fn supports_simple_recursion() {
                let env = Env::new_global();
                declare(
                    &env,
                    "fun factorial(value) {
                        if (value <= 1) return 1;
                        return value * factorial(value - 1);
                    }",
                );

                assert_eq!(number_in(&env, "factorial(5)"), 120.0);
            }

            #[test]
            fn parameter_shadows_global_without_overwriting_it() {
                let env = Env::new_global();
                declare(
                    &env,
                    "var value = 10;
                     fun change(value) { value = 20; return value; }",
                );

                assert_eq!(number_in(&env, "change(1)"), 20.0);
                assert_eq!(number_in(&env, "value"), 10.0);
            }
        }

        mod function_expressions {
            use super::*;

            #[test]
            fn produces_anonymous_callable_with_arity() {
                let env = Env::new_global();
                declare(&env, "var f = fun (left, right) { return left + right; };");

                let Some(CallableValue(function)) = Env::get(&env, "f") else {
                    panic!("expected f to be bound to a callable");
                };
                assert_eq!(function.get_name(), "anon (");
                assert_eq!(function.get_arity(), 2);
                assert_eq!(CallableValue(function).to_string(), "<fn anon (>");
            }

            #[test]
            fn can_be_bound_and_called() {
                let env = Env::new_global();
                declare(&env, "var increment = fun (n) { return n + 1; };");

                assert_eq!(number_in(&env, "increment(41)"), 42.0);
            }

            #[test]
            fn grouped_iife_returns_value() {
                let env = Env::new_global();

                assert_eq!(number_in(&env, "(fun () { return 42; })()"), 42.0);
            }

            #[test]
            fn ungrouped_iife_expression_returns_value() {
                let env = Env::new_global();

                assert_eq!(number_in(&env, "fun (a) { return a + 1; }(41)"), 42.0);
            }

            #[test]
            fn iife_with_arguments() {
                let env = Env::new_global();

                assert_eq!(
                    number_in(&env, "(fun (a, b) { return a + b; })(20, 22)"),
                    42.0
                );
            }

            #[test]
            fn empty_iife_returns_nil() {
                let env = Env::new_global();

                assert_nil(eval_in(&env, "(fun () {})()").unwrap());
            }

            #[test]
            fn discarded_anonymous_function_evaluates_to_callable() {
                let env = Env::new_global();
                let results = evaluate_script(&env, "fun () {};").unwrap();

                assert!(matches!(
                    results.as_slice(),
                    [Normal(Some(CallableValue(_)))]
                ));
            }

            #[test]
            fn book_thrice_passes_function_expression_as_argument() {
                let env = Env::new_global();
                declare(
                    &env,
                    "var observed = 0;
                     fun thrice(fn) {
                        for (var i = 1; i <= 3; i = i + 1) {
                            fn(i);
                        }
                     }
                     thrice(fun (a) {
                        observed = observed * 10 + a;
                     });",
                );

                assert_eq!(number_in(&env, "observed"), 123.0);
            }

            #[test]
            fn closure_captures_enclosing_binding() {
                let env = Env::new_global();
                declare(
                    &env,
                    "fun make_adder(n) {
                        return fun (x) { return x + n; };
                     }
                     var add_two = make_adder(2);",
                );

                assert_eq!(number_in(&env, "add_two(3)"), 5.0);
            }

            #[test]
            fn nested_anonymous_function_can_be_returned_and_called() {
                let env = Env::new_global();
                declare(
                    &env,
                    "var make_inner = fun () {
                        return fun () { return 7; };
                     };
                     var inner = make_inner();",
                );

                assert_eq!(number_in(&env, "inner()"), 7.0);
            }

            #[test]
            fn return_inside_anonymous_function() {
                let env = Env::new_global();

                assert_eq!(number_in(&env, "(fun () { return 1; 2; })()"), 1.0);
            }

            #[test]
            fn bare_return_from_iife_is_nil() {
                let env = Env::new_global();

                assert_nil(eval_in(&env, "(fun () { return; })()").unwrap());
            }

            #[test]
            fn return_inside_while_exits_anonymous_function() {
                let env = Env::new_global();

                assert_eq!(
                    number_in(&env, "(fun () { while (true) return 1; return 2; })()"),
                    1.0
                );
            }

            #[test]
            fn falling_off_end_returns_nil() {
                let env = Env::new_global();
                declare(&env, "var f = fun () { 1; };");

                assert_nil(eval_in(&env, "f()").unwrap());
            }

            #[test]
            fn late_bound_recursion_through_variable() {
                let env = Env::new_global();
                declare(
                    &env,
                    "var fact;
                     fact = fun (n) {
                        if (n <= 1) return 1;
                        return n * fact(n - 1);
                     };",
                );

                assert_eq!(number_in(&env, "fact(5)"), 120.0);
            }

            #[test]
            fn ternary_can_select_and_invoke_function_expression() {
                let env = Env::new_global();

                assert_eq!(
                    number_in(
                        &env,
                        "(true ? fun () { return 1; } : fun () { return 2; })()"
                    ),
                    1.0
                );
                assert_eq!(
                    number_in(
                        &env,
                        "(false ? fun () { return 1; } : fun () { return 2; })()"
                    ),
                    2.0
                );
            }

            #[test]
            fn grouped_print_iife_runs() {
                let env = Env::new_global();
                let results = evaluate_script(
                    &env,
                    r#"
                    (fun () {
                        print "fun!";
                    })();
                    "#,
                )
                .unwrap();

                assert!(matches!(results.as_slice(), [Normal(Some(Value::Nil))]));
            }

            #[test]
            fn too_few_arguments_is_an_error() {
                let env = Env::new_global();

                let Err(RuntimeError::EvaluationError(message, _)) =
                    eval_in(&env, "(fun (a) { return a; })()")
                else {
                    panic!("expected arity error");
                };
                assert!(message.contains("Expected 1 arguments but got 0"));
            }

            #[test]
            fn too_many_arguments_is_an_error() {
                let env = Env::new_global();

                let Err(RuntimeError::EvaluationError(message, _)) =
                    eval_in(&env, "(fun () { return 1; })(1)")
                else {
                    panic!("expected arity error");
                };
                assert!(message.contains("Expected 0 arguments but got 1"));
            }
        }

        mod runtime_errors {
            use super::*;

            #[test]
            fn too_few_arguments_is_an_error() {
                let env = Env::new_global();
                declare(&env, "fun add(left, right) { return left + right; }");

                let Err(RuntimeError::EvaluationError(message, token)) = eval_in(&env, "add(1)")
                else {
                    panic!("expected arity error");
                };
                assert!(message.contains("Expected 2 arguments but got 1"));
                assert_eq!(token.token_type, TokenType::RightParen);
            }

            #[test]
            fn too_many_arguments_is_an_error() {
                let env = Env::new_global();
                declare(&env, "fun identity(value) { return value; }");

                let Err(RuntimeError::EvaluationError(message, _)) =
                    eval_in(&env, "identity(1, 2)")
                else {
                    panic!("expected arity error");
                };
                assert!(message.contains("Expected 1 arguments but got 2"));
            }

            #[test]
            fn calling_non_callable_value_is_an_error() {
                let env = Env::new_global();
                declare(&env, "var value = 42;");

                let Err(RuntimeError::EvaluationError(message, _)) = eval_in(&env, "value()")
                else {
                    panic!("expected non-callable error");
                };
                assert!(message.contains("is not callable"));
            }

            #[test]
            fn missing_callee_is_an_identifier_error() {
                let env = Env::new_global();

                assert!(matches!(
                    eval_in(&env, "missing(1)"),
                    Err(RuntimeError::IdentifierNotFound(token)) if token.lexeme == "missing"
                ));
            }

            #[test]
            fn argument_error_prevents_function_body_execution() {
                let env = Env::new_global();
                declare(
                    &env,
                    "var touched = false;
                     fun touch(value) { touched = true; return value; }",
                );

                assert!(matches!(
                    eval_in(&env, "touch(missing)"),
                    Err(RuntimeError::IdentifierNotFound(_))
                ));
                assert_bool(eval_in(&env, "touched").unwrap(), false);
            }

            #[test]
            fn function_body_error_is_propagated() {
                let env = Env::new_global();
                declare(&env, "fun fail(unused) { return missing; }");

                assert!(matches!(
                    eval_in(&env, "fail(nil)"),
                    Err(RuntimeError::IdentifierNotFound(token)) if token.lexeme == "missing"
                ));
            }
        }

        mod book_lox_compatibility {
            use super::*;

            #[test]
            fn falling_off_end_returns_nil() {
                let env = Env::new_global();
                declare(&env, "fun increment(value) { value + 1; }");

                assert_nil(eval_in(&env, "increment(41)").unwrap());
            }

            #[test]
            fn return_inside_while_exits_function() {
                let env = Env::new_global();
                declare(
                    &env,
                    "fun loop_return(unused) {
                        while (true) return 1;
                        return 2;
                     }",
                );

                assert_eq!(number_in(&env, "loop_return(nil)"), 1.0);
            }

            #[test]
            fn separate_calls_have_independent_activation_environments() {
                let env = Env::new_global();
                declare(
                    &env,
                    "fun make_counter(seed) {
                        fun increment(amount) {
                            seed = seed + amount;
                            return seed;
                        }
                        return increment;
                     }",
                );
                declare(&env, "var first = make_counter(0);");
                declare(&env, "var second = make_counter(100);");

                assert_eq!(number_in(&env, "first(1)"), 1.0);
                assert_eq!(number_in(&env, "second(1)"), 101.0);
                assert_eq!(number_in(&env, "first(1)"), 2.0);
            }

            #[test]
            fn native_clock_returns_msseconds_and_has_native_display() {
                use std::time::{SystemTime, UNIX_EPOCH};

                let env = Env::new_global();
                crate::rlox::natives::define_clock(env.clone());
                let before = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as f64;

                let value = eval_in(&env, "clock()").unwrap();
                let after = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as f64;
                let Value::Number(timestamp) = value else {
                    panic!("expected clock() to return a number");
                };

                assert!(
                    (before..=after).contains(&timestamp),
                    "clock() returned {timestamp}, expected seconds in {before}..={after}"
                );
                assert_eq!(Env::get(&env, "clock").unwrap().to_string(), "<fn clock>");
            }
        }
    }
}
