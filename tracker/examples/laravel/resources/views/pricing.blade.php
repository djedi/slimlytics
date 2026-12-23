@extends('layouts.app')

@section('content')
    <h1>Pricing</h1>
    {{-- Optional custom event; only the event name and these static props are sent. --}}
    <button type="button" data-slimlytics-event="signup_click" data-slimlytics-plan="pro">Start trial</button>
@endsection
